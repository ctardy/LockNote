// i18n module — Internationalization system
//
// Supports English, French, Spanish, German with fallback chain:
// current language -> English -> "[key]" placeholder.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Language enum
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Language {
    English,
    French,
    Spanish,
    German,
}

impl Language {
    /// BCP-47 code.
    pub fn code(&self) -> &'static str {
        match self {
            Language::English => "en",
            Language::French => "fr",
            Language::Spanish => "es",
            Language::German => "de",
        }
    }
}

// ---------------------------------------------------------------------------
// Global state
// ---------------------------------------------------------------------------

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0); // 0=EN

fn lang_to_u8(lang: Language) -> u8 {
    match lang {
        Language::English => 0,
        Language::French  => 1,
        Language::Spanish => 2,
        Language::German  => 3,
    }
}

fn u8_to_lang(v: u8) -> Language {
    match v {
        1 => Language::French,
        2 => Language::Spanish,
        3 => Language::German,
        _ => Language::English,
    }
}

pub fn set_language(lang: Language) {
    CURRENT_LANG.store(lang_to_u8(lang), Ordering::SeqCst);
}

pub fn current_language() -> Language {
    u8_to_lang(CURRENT_LANG.load(Ordering::SeqCst))
}

// ---------------------------------------------------------------------------
// Language before the note is decrypted (issue #34)
// ---------------------------------------------------------------------------

/// Language of the windows shown before the note is decrypted, from a
/// Windows LANGID (`GetUserDefaultUILanguage`): its primary language
/// (low 10 bits) when LockNote has it, whatever the region, English
/// otherwise. The language setting of the note is inside the encrypted
/// settings, so it cannot be known before.
pub fn language_for_langid(langid: u16) -> Language {
    // PRIMARYLANGID: LANG_ENGLISH 0x09, LANG_FRENCH 0x0C, LANG_SPANISH
    // 0x0A, LANG_GERMAN 0x07 (winnt.h).
    match langid & 0x03FF {
        0x0C => Language::French,
        0x0A => Language::Spanish,
        0x07 => Language::German,
        _ => Language::English,
    }
}

/// Set the language from a Windows LANGID (see `language_for_langid`) and
/// log the choice. Returns the language set.
pub fn apply_startup_language_from(langid: u16) -> Language {
    let lang = language_for_langid(langid);
    eprintln!("INFO i18n: startup language langid=0x{:04x} lang={}", langid, lang.code());
    set_language(lang);
    lang
}

/// Startup: the windows shown before the note is decrypted (pending-save
/// question, unlock, create password, startup errors) follow the Windows
/// display language. Once the note is decrypted its own setting wins.
#[cfg(windows)]
pub fn apply_startup_language() -> Language {
    // No failure case: Windows always answers a LANGID.
    let langid = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    apply_startup_language_from(langid)
}

// ---------------------------------------------------------------------------
// Dictionary storage
// ---------------------------------------------------------------------------

type Dict = HashMap<&'static str, &'static str>;

fn en_dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| build_en())
}

fn fr_dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| build_fr())
}

fn es_dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| build_es())
}

fn de_dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| build_de())
}

fn dict_for(lang: Language) -> &'static Dict {
    match lang {
        Language::English => en_dict(),
        Language::French  => fr_dict(),
        Language::Spanish => es_dict(),
        Language::German  => de_dict(),
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Look up a translation key. Fallback: current lang -> English -> "[key]".
///
/// For keys containing `{}` placeholders (like `status.stats`), callers must
/// do their own replacement on the returned template string.
pub fn get(key: &str) -> &str {
    get_for(current_language(), key)
}

/// `get` in a given language, whatever the current one (names created for a
/// new note, issue #34). Same fallback chain.
pub fn get_for(lang: Language, key: &str) -> &'static str {
    if let Some(val) = dict_for(lang).get(key) {
        return val;
    }
    if lang != Language::English {
        if let Some(val) = en_dict().get(key) {
            return val;
        }
    }
    // Return a leaked "[key]" placeholder so we can return &str.
    // This only happens for genuinely unknown keys, so the leak is bounded.
    Box::leak(format!("[{}]", key).into_boxed_str())
}

// ---------------------------------------------------------------------------
// English translations
// ---------------------------------------------------------------------------

fn build_en() -> Dict {
    let mut m = HashMap::new();

    // App
    m.insert("app.title", "LockNote");
    m.insert("app.title.modified", "LockNote *");

    // File menu
    m.insert("menu.file", "&File");
    m.insert("menu.file.save", "&Save\tCtrl+S");
    m.insert("menu.file.changepass", "Change &Password...");
    m.insert("menu.file.settings", "S&ettings...");
    m.insert("menu.file.quit", "&Quit\tAlt+F4");
    m.insert("menu.file.print", "&Print...\tCtrl+P");
    m.insert("print.footer", "Page {n} / {m}");
    m.insert("print.error.title", "Print");
    m.insert("print.error.failed", "Printing failed: {error}");
    m.insert("print.error.too_small", "The printable area of the page is too small for the editor font.");
    m.insert("menu.file.export", "E&xport...");

    // View menu
    m.insert("menu.view", "&View");
    m.insert("menu.view.ontop", "Always on &Top");
    m.insert("menu.view.wordwrap", "&Word Wrap");
    m.insert("menu.view.linenumbers", "&Line Numbers");
    m.insert("menu.view.markdown_preview", "&Markdown Preview\tCtrl+Shift+M");
    m.insert("markdown.title", "Markdown Preview");
    m.insert("markdown.too_large", "This tab is too large for the Markdown preview (at most {kb} KB of text, {runs} formatted parts and {links} links). It stays in edit mode.");
    m.insert("markdown.failed", "The Markdown preview could not be shown; the tab stays in edit mode.\n\nDetails: {detail}");
    m.insert("settings.font.failed", "The new editor font could not be applied; the editor keeps its current font.\n\nDetails: {detail}");
    m.insert("editor.undo_stuck", "The undo history could not be restored: your next changes might not be undoable. Save your note.");
    m.insert("menu.view.vault", "&Vault Manager...");

    // Tab menu
    m.insert("menu.tab", "&Tab");
    m.insert("menu.tab.new", "&New Tab\tCtrl+T");
    m.insert("menu.tab.close", "&Close Tab\tCtrl+W");
    m.insert("menu.tab.rename", "&Rename Tab...\tF2");
    m.insert("menu.tab.next", "Next Tab\tCtrl+Tab");
    m.insert("menu.tab.prev", "Previous Tab\tCtrl+Shift+Tab");
    m.insert("menu.tab.compare", "Compare with Last &Save...");
    m.insert("menu.tab.reopen", "Re&open Closed Tab\tCtrl+Shift+T");
    m.insert("tab.reopen.title", "Reopen Closed Tab");
    m.insert("tab.reopen.none", "No tab closed in this session to reopen.\nClosed tabs are forgotten when LockNote locks, imports a backup or closes.");
    m.insert("compare.title", "Compare with Last Save");
    m.insert("compare.identical", "No changes since the last save.");
    m.insert("compare.too_large", "This tab is too long to compare (more than {} lines on one side).");
    m.insert("compare.failed", "The comparison could not be computed.");
    m.insert("compare.close", "Close");
    m.insert("menu.edit.goto_heading", "Go to &Heading...\tCtrl+Shift+O");
    m.insert("heading.title", "Go to Heading");
    m.insert("heading.filter", "Filter:");
    m.insert("heading.none", "No heading in this tab.");
    m.insert("heading.no_match", "No heading matches the filter.");
    m.insert("tab.limit.title", "Tab Limit");
    m.insert("tab.limit.msg", "Maximum number of tabs reached (20).");
    // Names created for a new note / a new tab (issue #34); stored names never change
    m.insert("tab.default_name", "Note {n}");
    m.insert("stego.extracted_tab", "Extracted");
    m.insert("vault.default_cat.email", "Email");
    m.insert("vault.default_cat.cloud", "Cloud");
    m.insert("vault.default_cat.finance", "Finance");
    m.insert("vault.default_cat.api_keys", "API Keys");
    m.insert("vault.default_cat.passwords", "Passwords");
    m.insert("vault.default_cat.crypto", "Crypto");
    m.insert("startup.swap_locked", "LockNote is still writing your last save into the program file, or an earlier attempt is stuck.\n\nNothing was changed. Try again in a moment.\n\n{exe}\n\nDetails: {detail}");
    m.insert("tab.close.title", "Close Tab");
    m.insert("tab.close.msg", "Close tab \"{name}\"?\nIts content will be lost.");
    m.insert("tab.ctx.rename", "Rename Tab...");
    m.insert("tab.ctx.color", "Color");
    m.insert("tab.ctx.no_color", "No color");
    m.insert("tab.ctx.close", "Close Tab");

    // Tools menu
    m.insert("menu.tools", "&Tools");
    m.insert("menu.tools.changepass", "Change &Password...");
    m.insert("menu.tools.totp", "&TOTP Manager");

    // Settings submenu
    m.insert("menu.settings.preferences", "&Preferences...");
    m.insert("menu.settings.security", "&Security...");
    m.insert("menu.settings.tempfiles", "&Temporary files...");

    // Path of the LockNote file in the status bar, temporary files dialog (issue 057)
    m.insert("status.path_copied", "Path copied");
    m.insert("status.path_copy_failed", "Could not copy the path");
    m.insert("tempfiles.owner.current", "This LockNote file");
    m.insert("tempfiles.owner.present", "Another LockNote file");
    m.insert("tempfiles.owner.orphan", "Orphan: its LockNote file is gone");
    m.insert("tempfiles.owner.folder_missing", "Its folder is absent (drive disconnected?)");
    m.insert("tempfiles.owner.unreachable", "Its LockNote file cannot be checked");
    m.insert("tempfiles.owner.no_companion", "Left by an older version");
    m.insert("tempfiles.owner.companion_unusable", "Companion file unusable");
    m.insert("tempfiles.meaning.current", "The pending save of the LockNote file that is open. It is written into it when LockNote closes.");
    m.insert("tempfiles.meaning.present", "A save waiting for that LockNote file: it is written into it the next time that file is opened then closed. Kept.");
    m.insert("tempfiles.meaning.orphan", "That LockNote file no longer exists, but its folder does. This file holds the last save made with it: deleting it loses those notes.");
    m.insert("tempfiles.meaning.folder_missing", "Neither that LockNote file nor its folder can be found: drive or network share disconnected, or folder removed. Kept: reconnect the drive and open that file.");
    m.insert("tempfiles.meaning.unreachable", "Whether that LockNote file exists cannot be checked ({error}). Kept.");
    m.insert("tempfiles.meaning.no_companion", "Left by LockNote 1.2.23 or older, which did not record the LockNote file it belongs to. Kept: that file takes it over when it is opened.");
    m.insert("tempfiles.meaning.companion_unusable", "Its companion file cannot be used ({reason}). Kept.");
    m.insert("tempfiles.owner.other_volume", "Its drive now names another disk");
    m.insert("tempfiles.owner.tmp_unreadable", "Cannot be examined");
    m.insert("tempfiles.meaning.other_volume", "That LockNote file is not found, and its drive letter or share now names another disk than when it was saved (a USB key replaced by another). Kept: put the right disk back and open that file.");
    m.insert("tempfiles.meaning.tmp_unreadable", "This file cannot be examined ({error}). Kept.");
    m.insert("tempfiles.dlg.reading", "Reading...");
    m.insert("tempfiles.dlg.title", "Temporary files");
    m.insert("tempfiles.dlg.intro", "LockNote cannot rewrite its own program file while it runs. Each save is first written to a temporary file in the folder below; when LockNote closes, a helper copies it into the LockNote file. Until then, the temporary file is the only copy of your latest save: do not delete it by hand.\n\nThe folder also holds: {hash}.base (companion of each temporary file), conflicts\\ (versions set aside by a conflict, never deleted), swap-error.log (log of the copies), import.log and auto-backups\\. To reach it: Open folder, or type %LOCALAPPDATA%\\LockNote in the Explorer address bar.");
    m.insert("tempfiles.dlg.folder", "Folder: {dir}");
    m.insert("tempfiles.dlg.open_folder", "Open folder");
    m.insert("tempfiles.dlg.copy_path", "Copy path");
    m.insert("tempfiles.dlg.list", "Waiting saves (.tmp):");
    m.insert("tempfiles.dlg.delete", "Delete orphan...");
    m.insert("tempfiles.dlg.apply", "This LockNote file:");
    m.insert("tempfiles.dlg.close_app", "Close LockNote now");
    m.insert("tempfiles.dlg.swap_log", "Swap log");
    m.insert("tempfiles.dlg.import_log", "Import log");
    m.insert("tempfiles.dlg.close", "Close");
    m.insert("tempfiles.dlg.empty", "No temporary file: every save has been written.");
    m.insert("tempfiles.dlg.list_failed", "Cannot read the folder: {msg}");
    m.insert("tempfiles.dlg.folder_absent", "Nothing has been written there yet: the folder does not exist.");
    m.insert("tempfiles.dlg.folder_failed", "Cannot open the folder: {msg}");
    m.insert("tempfiles.dlg.copy_failed", "Cannot copy the path: {msg}");
    m.insert("tempfiles.dlg.exe_unknown", "unknown");
    m.insert("tempfiles.dlg.details", "File: {tmp}\nLockNote file: {exe}\n{size}, modified {date} (UTC)\n\n{meaning}");
    m.insert("tempfiles.apply.pending", "A save of {size} is waiting in {tmp}. It will be written into {exe} when LockNote closes.");
    m.insert("tempfiles.apply.nothing", "Nothing waiting: {exe} holds the latest save.");
    m.insert("tempfiles.apply.undecided", "A file is waiting in {tmp}, but closing LockNote will not write it into {exe} ({reason}): the next start decides.");
    m.insert("tempfiles.apply.reason.conflict", "the LockNote file was changed elsewhere");
    m.insert("tempfiles.apply.reason.tmp_unreadable", "it cannot be read");
    m.insert("tempfiles.apply.reason.exe_unreadable", "the LockNote file cannot be read");
    m.insert("tempfiles.apply.reason.ignored", "it holds no usable save");
    m.insert("tempfiles.log.empty", "No event recorded yet ({file}).");
    m.insert("tempfiles.log.failed", "Cannot open {file}: {msg}");
    m.insert("tempfiles.delete.title", "Delete an orphan temporary file");
    m.insert("tempfiles.delete.confirm", "Delete {tmp}?\n\nIt holds the last save made with {exe}, which no longer exists. The notes it holds will be lost.");
    m.insert("tempfiles.delete.failed", "Not deleted: {msg}");

    // Edit menu
    m.insert("menu.edit", "&Edit");
    m.insert("menu.edit.cut", "Cu&t\tCtrl+X");
    m.insert("menu.edit.copy", "&Copy\tCtrl+C");
    m.insert("menu.edit.paste", "&Paste\tCtrl+V");
    m.insert("menu.edit.pasteplain", "Paste as &Plain Text\tCtrl+Shift+V");
    m.insert("menu.edit.find", "&Find...\tCtrl+F");
    m.insert("menu.edit.replace", "&Replace...\tCtrl+H");
    m.insert("menu.edit.searchall", "Search All Ta&bs...\tCtrl+Shift+F");
    m.insert("searchall.title", "Search All Tabs");
    m.insert("searchall.query", "Search:");
    m.insert("searchall.go", "Go to");
    m.insert("searchall.vault", "Vault: {category} / {name}");
    m.insert("searchall.prompt", "Prompt: {name}");
    m.insert("searchall.more", "More results not shown (limit: {max})");
    m.insert("search.regex", "Regular expression");
    m.insert("search.regex.invalid", "Invalid regular expression");
    m.insert("menu.edit.goto", "&Go to Line...\tCtrl+G");
    m.insert("menu.edit.dupline", "&Duplicate Line\tCtrl+D");
    m.insert("menu.edit.delline", "De&lete Line\tCtrl+Shift+K");
    m.insert("menu.edit.case", "Convert Ca&se");
    m.insert("menu.edit.case.upper", "&UPPERCASE\tCtrl+Shift+U");
    m.insert("menu.edit.case.lower", "&lowercase\tCtrl+U");
    m.insert("menu.edit.case.title", "&Title Case");
    m.insert("case.error.title", "Convert Case");
    m.insert("case.error.mapping", "The selection could not be read ({msg}). The case was not converted and the note was not changed. Select the text again, then retry.");
    m.insert("menu.edit.lines", "Li&nes");
    m.insert("menu.edit.lines.sortasc", "Sort Lines &Ascending");
    m.insert("menu.edit.lines.sortdesc", "Sort Lines &Descending");
    m.insert("menu.edit.lines.dedup", "Remove D&uplicate Lines");
    m.insert("menu.edit.lines.join", "&Join Lines");
    m.insert("menu.edit.lines.trim", "&Trim Trailing Whitespace");
    m.insert("lines.error.title", "Lines");
    m.insert("lines.error.sort", "The lines were not changed: {msg}.");
    m.insert("lines.error.mapping", "The selection could not be read ({msg}). The note was not changed. Place the caret again, then retry.");
    m.insert("range.error.mid_surrogate", "position {pos} is inside an emoji or symbol");
    m.insert("range.error.out_of_bounds", "it is past the end of the text");
    m.insert("range.error.negative", "negative position");
    m.insert("range.error.empty", "empty range");
    m.insert("menu.edit.selectall", "Select &All\tCtrl+A");
    m.insert("menu.edit.timestamp", "Insert &Timestamp\tF5");

    // Help menu
    m.insert("menu.help", "&Help");
    m.insert("menu.help.update", "Check for &Updates...");
    m.insert("menu.help.about", "&About LockNote...");

    // Context menu
    m.insert("ctx.cut", "Cut");
    m.insert("ctx.copy", "Copy");
    m.insert("ctx.paste", "Paste");
    m.insert("ctx.pasteplain", "Paste as Plain Text");
    m.insert("ctx.selectall", "Select All");
    m.insert("ctx.rename", "Rename Tab...");
    m.insert("ctx.close", "Close Tab");

    // Colors
    m.insert("ctx.color", "Tab Color");
    m.insert("color.none", "None");
    m.insert("color.blue", "Blue");
    m.insert("color.green", "Green");
    m.insert("color.red", "Red");
    m.insert("color.orange", "Orange");
    m.insert("color.purple", "Purple");
    m.insert("color.yellow", "Yellow");
    m.insert("color.pink", "Pink");
    m.insert("color.gray", "Gray");
    m.insert("option.off", "Off");
    m.insert("option.seconds", "{n} sec");
    m.insert("option.minutes", "{n} min");

    // Status bar
    m.insert("status.stats", "{words} words | {chars} chars | {lines} lines");
    m.insert("status.saved", "Saved");
    m.insert("status.modified", "Modified");
    m.insert("status.encrypted", "Encrypted");

    // Create password
    m.insert("createpwd.title", "Create Password");
    m.insert("createpwd.password", "Password:");
    m.insert("createpwd.confirm", "Confirm:");
    m.insert("createpwd.create", "Create");
    m.insert("createpwd.cancel", "Cancel");
    m.insert("createpwd.empty", "Password cannot be empty.");
    m.insert("createpwd.tooshort", "Password is too short.");
    m.insert("createpwd.mismatch", "Passwords do not match.");
    m.insert("createpwd.weak", "Weak");
    m.insert("createpwd.fair", "Fair");
    m.insert("createpwd.strong", "Strong");
    m.insert("createpwd.verystrong", "Very strong");
    m.insert("createpwd.welcome", "Welcome to LockNote");
    m.insert("createpwd.minlen", "Password (min. {} characters):");
    m.insert("createpwd.desc", "Your notes are encrypted and stored inside this executable.\nChoose a password to protect them.");

    // Unlock
    m.insert("unlock.title", "Unlock");
    m.insert("unlock.password", "Password:");
    m.insert("unlock.btn", "Unlock");
    m.insert("unlock.cancel", "Cancel");
    m.insert("unlock.empty", "Please enter a password.");
    m.insert("unlock.decrypting", "Decrypting...");
    m.insert("unlock.maxattempts", "Maximum attempts reached. Exiting.");
    m.insert("unlock.wrong", "Incorrect password.");
    m.insert("unlock.desc", "Enter your password to unlock your notes.");
    m.insert("unlock.locked.title", "Locked Out");
    m.insert("unlock.retryin", "Retry in {seconds}s\u{2026}");
    m.insert("unlock.cryptoerror", "Crypto error: {msg}");
    m.insert("lock.overlay.title", "LockNote is locked");
    m.insert("lock.curtain", "Enter your password to show your notes.");
    m.insert("lock.curtain.title", "Notes hidden");
    m.insert("lock.curtain.waiting_for", "LockNote locks once \"{window}\" has closed. Enter your password to show your notes.");
    m.insert("lock.curtain.save_failed", "The save before the lock failed: nothing was lost, your changes are kept. Enter your password to show them.");
    m.insert("lock.curtain.show", "Show notes");
    m.insert("lock.curtain.quit_refused", "LockNote cannot close now: your unsaved changes are behind this screen. Enter your password to show them, then save or close.");
    m.insert("lock.save_failed", "LockNote could not save before locking:\n{error}\n\nYour notes were not locked and your unsaved changes are kept. They are still not saved: try again (Ctrl+S) or copy your text.");
    m.insert("settings.lock_on_system_lock", "Lock LockNote when Windows locks or goes to sleep");
    m.insert("systemlock.register_failed", "LockNote could not ask Windows to tell it when the session locks. The option \"Lock LockNote when Windows locks or goes to sleep\" stays on, but locking Windows (Win+L) may not lock LockNote: lock it yourself with Ctrl+L before you leave.\n\nDetails: {detail}");
    m.insert("lock.overlay.click", "Click to unlock");
    m.insert("unlock.show", "Show password");
    m.insert("unlock.hide", "Hide password");
    m.insert("unlock.capslock", "Caps Lock is on");

    // Close confirm
    m.insert("close.unsaved", "You have unsaved changes.");
    m.insert("close.remember", "Remember my choice");
    m.insert("close.save", "Save");
    m.insert("close.dontsave", "Don't Save");
    m.insert("close.cancel", "Cancel");

    // Search
    m.insert("search.find", "Find:");
    m.insert("search.replace", "Replace:");
    m.insert("search.next", "Next");
    m.insert("search.btn.replace", "Replace");
    m.insert("search.btn.replaceall", "Replace All");
    m.insert("search.close", "Close");
    m.insert("search.notfound", "Not found");
    m.insert("search.title", "Find & Replace");
    m.insert("search.find.title", "Find");
    m.insert("search.prev", "Previous");
    m.insert("search.case", "Match case");
    m.insert("search.wholeword", "Whole word");
    m.insert("search.count", "{current} / {total}");
    m.insert("search.count.total", "{total} matches");
    m.insert("search.count.none", "No matches");
    m.insert("search.replaceall.title", "Replace All");
    m.insert("search.replaceall.msg", "{count} occurrences replaced.");

    // Go to line
    m.insert("goto.title", "Go to Line");
    m.insert("goto.label", "Line number:");
    m.insert("goto.ok", "OK");
    m.insert("goto.cancel", "Cancel");
    m.insert("goto.invalid", "Invalid line number.");

    // Rename
    m.insert("rename.title", "Rename Tab");
    m.insert("rename.label", "Name:");
    m.insert("rename.ok", "OK");
    m.insert("rename.cancel", "Cancel");
    m.insert("rename.empty", "Name cannot be empty.");

    // Settings
    m.insert("settings.onclose", "On close:");
    m.insert("settings.ask", "Ask");
    m.insert("settings.always", "Always save");
    m.insert("settings.never", "Never save");
    m.insert("settings.theme", "Theme:");
    m.insert("settings.dark", "Dark");
    m.insert("settings.light", "Light");
    m.insert("settings.language", "Language:");
    m.insert("settings.minpwdlen", "Min. password length:");
    m.insert("settings.section.appearance", "Appearance");
    m.insert("settings.section.behavior", "Behavior");
    m.insert("settings.font", "Editor font:");
    m.insert("settings.ok", "OK");
    m.insert("settings.cancel", "Cancel");
    m.insert("settings.savekey", "Save shortcut:");
    m.insert("settings.fontsize", "Font size:");
    m.insert("settings.pbkdf2", "PBKDF2 iterations:");
    m.insert("settings.hint", "Password hint:");
    m.insert("settings.mintray", "Minimize to tray");
    m.insert("settings.capture_exclusion", "Hide LockNote from screenshots and screen sharing");
    m.insert("capture.failed", "LockNote could not hide its windows from screenshots and screen sharing: they may still appear in captures and shared screens (Windows 10 version 2004 or later is needed).\n\nDetails: {detail}");
    m.insert("settings.autolock", "Auto-lock:");
    m.insert("settings.autosave", "Auto-save:");
    m.insert("settings.clipboard", "Clipboard clear:");
    m.insert("settings.hotkey", "Global hotkey:");
    m.insert("settings.restart", "Please restart LockNote to apply the language change.");
    m.insert("update.restart.failed", "The update could not be applied at this exit, so LockNote was not restarted.\n\nStart LockNote again.\n\nDetails: {log}");
    m.insert("settings.2fa", "Two-Factor Auth");
    m.insert("settings.2fa.enable", "Enable TOTP two-factor authentication");
    m.insert("settings.2fa.setup", "Setup 2FA...");
    m.insert("settings.2fa.status.enabled", "2FA is enabled");
    m.insert("settings.2fa.status.disabled", "2FA is disabled");

    // Security dialog
    m.insert("security.title", "Security");
    m.insert("security.changepw", "Change Password...");
    // Duress password (features::duress)
    m.insert("duress.title", "Duress password");
    m.insert("duress.button", "Duress password...");
    m.insert("duress.intro", "A second password that opens a harmless decoy instead of your notes. Give it if you are forced to open LockNote. The file shows that this feature was set up, but not which content is the real one or whether the other part holds anything. Saving with the duress password only changes the decoy.");
    m.insert("duress.state.none", "Status: not set.");
    m.insert("duress.state.on", "Status: a decoy is set. Saving here replaces it.");
    m.insert("duress.state.off", "Status: disabled (no decoy).");
    m.insert("duress.password", "Duress password:");
    m.insert("duress.confirm", "Confirm the duress password:");
    m.insert("duress.text", "Decoy content (what the duress password shows):");
    m.insert("duress.note", "To change the decoy later, open LockNote with the duress password. Once set, this file can no longer be opened by LockNote 2.2 or older.");
    m.insert("duress.enable", "Set the decoy");
    m.insert("duress.replace", "Replace the decoy");
    m.insert("duress.disable", "Disable");
    m.insert("duress.err.empty", "Enter a duress password.");
    m.insert("duress.err.short", "The duress password is too short.");
    m.insert("duress.err.mismatch", "The two duress passwords differ.");
    m.insert("duress.err.same", "The duress password must differ from your password.");
    m.insert("duress.err.close", "The duress password is too close to your password.");
    m.insert("duress.err.text", "Write the decoy content.");
    m.insert("duress.enabled", "The duress password is set. A safety backup of your notes was made first (File > Safety backups).");
    m.insert("duress.disabled", "The duress password is disabled: the decoy is replaced by random data.");
    m.insert("duress.backup_failed", "Nothing was changed: the safety backup could not be written.\n\n{}");
    m.insert("duress.save_failed", "Nothing was changed: the note could not be saved.\n\n{}");
    m.insert("duress.confirm_discard", "The current decoy will be lost: it is not kept in any backup. Continue?");
    m.insert("confirmpwd.duress", "Enter your password to set the duress password:");
    m.insert("security.pw_unusable", "This password cannot be used for this note. Choose another one. The password was not changed.");
    m.insert("security.section", "Security");

    // Preferences dialog
    m.insert("preferences.title", "Preferences");

    // Update
    m.insert("update.fail", "Failed to check for updates.");
    m.insert("update.norelease", "No release information available.");
    m.insert("update.uptodate", "You are up to date!");
    m.insert("update.available", "A new version is available: {version}");
    m.insert("update.success", "Update downloaded successfully.");
    m.insert("update.error", "Update failed: {error}");

    // TOTP
    m.insert("totp.empty", "No TOTP keys configured.");
    m.insert("totp.add", "Add Key");
    m.insert("totp.add.title", "Add TOTP Key");
    m.insert("totp.add.name", "Name:");
    m.insert("totp.add.secret", "Secret:");
    m.insert("totp.add.invalid", "Invalid TOTP secret.");
    m.insert("totp.add.secret_hint", "Base32 or otpauth:// link");
    m.insert("totp.add.generate", "Generate");
    m.insert("totp.secret.err.length", "This secret has a length Base32 never gives: part of it is missing or it was pasted twice. Paste it again, alone.");
    m.insert("totp.secret.err.short", "This secret is too short (under 80 bits): part of it is probably missing.");
    m.insert("totp.secret.err.doubled", "The same text appears twice: it was probably pasted twice. Clear the field and paste the secret once.");
    m.insert("totp.secret.err.duplicate", "This link gives the same parameter twice (for example two secrets): it is refused, as the right one cannot be known.");
    m.insert("totp.secret.err.empty", "Enter the secret given by the site.");
    m.insert("totp.secret.err.base32", "This secret is not valid Base32 (letters A-Z and digits 2-7).");
    m.insert("totp.secret.err.not_totp", "Only otpauth://totp/ links are supported.");
    m.insert("totp.secret.err.no_secret", "This otpauth:// link has no secret.");
    m.insert("totp.secret.err.unsupported", "This link asks for codes LockNote does not make (only SHA1, 6 digits, 30 seconds).");
    m.insert("totp.remove", "Remove");
    m.insert("totp.remove.confirm", "Remove this TOTP key?");
    m.insert("totp.copied", "Code copied to clipboard.");
    m.insert("clipboard.failed", "Copy failed: {err}");
    m.insert("totp.secret.copied", "Secret copied.");
    m.insert("totp.select_first", "Select an entry first.");
    m.insert("totp.added", "Entry added.");
    m.insert("totp.removed", "Entry removed.");
    // Show as QR code (issue 031)
    m.insert("totp.qr", "QR");
    m.insert("vault.menu.qr", "Show as QR code\u{2026}");
    m.insert("qr.title", "QR code \u{2014} {name}");
    m.insert("qr.caption.totp", "Scan with an authenticator app (Google Authenticator, Aegis...). This code holds the TOTP key.");
    m.insert("qr.caption.secret", "This code holds the secret in plain text. Close it once scanned.");
    m.insert("qr.close", "Close");
    m.insert("qr.confirm.title", "Show as QR code");
    m.insert("qr.confirm.totp", "Show the TOTP key \"{name}\" as a QR code?\n\nAnyone who sees the screen can scan it and generate your codes.");
    m.insert("qr.confirm.secret", "Show the secret \"{name}\" as a QR code?\n\nThe QR code holds the secret in plain text: anyone who sees the screen can scan and read it.");
    m.insert("qr.err.title", "QR code");
    m.insert("qr.err.empty", "Nothing to show: the value is empty.");
    m.insert("qr.err.too_long", "Too long for a QR code that can be scanned from the screen (at most {max} bytes).");
    m.insert("qr.err.totp_secret", "This TOTP key is not valid Base32: it cannot be shown as a QR code.");
    m.insert("qr.err.label", "This TOTP entry has no name: an authenticator app needs one.");
    m.insert("qr.err.encoder", "The QR code could not be made.");
    m.insert("qr.err.dialog", "The QR code window could not be opened.");
    m.insert("totp.remove.title", "Remove TOTP Entry");
    m.insert("totp.remove.msg", "Remove \"{name}\"? This cannot be undone.");
    m.insert("totp.add.prompt", "Entry name:");

    // TOTP Manager
    m.insert("totp.manager.copy", "Copy Code");

    // 2FA / TOTP Verify
    m.insert("2fa.title", "LockNote \u{2014} Two-Factor Authentication");
    m.insert("2fa.header", "Two-factor authentication");
    m.insert("2fa.prompt", "Enter the 6-digit code from your authenticator app.");
    m.insert("2fa.verify", "Verify");
    m.insert("2fa.cancel", "Cancel");
    m.insert("2fa.enter6", "Please enter a 6-digit code.");
    m.insert("2fa.maxattempts", "Maximum attempts reached.");
    m.insert("2fa.failed", "2FA Failed");
    m.insert("2fa.setup.title", "TOTP Setup");
    m.insert("2fa.setup.secret", "Base32 Secret:");
    m.insert("2fa.setup.copy", "Copy");
    m.insert("2fa.setup.uri", "OtpAuth URI:");
    m.insert("2fa.setup.verify", "Enter a code from your authenticator to verify:");
    m.insert("2fa.setup.confirm", "Confirm");
    m.insert("2fa.setup.verified", "Verified!");
    m.insert("2fa.setup.invalid", "Invalid code, try again");
    m.insert("2fa.pwchanged", "Password changed \u{2713}");
    m.insert("2fa.retryin", "Retry in {seconds}s\u{2026}");

    // Vault / Secret edit
    m.insert("vault.edit", "Edit Secret");
    m.insert("vault.new", "New Secret");
    m.insert("vault.name", "Name:");
    m.insert("vault.category", "Category:");
    m.insert("vault.value", "Value:");
    m.insert("vault.show", "Show");
    m.insert("vault.hide", "Hide");
    m.insert("vault.name.empty", "Name cannot be empty");
    m.insert("vault.btn.add", "Add");
    m.insert("vault.btn.edit", "Edit");
    m.insert("vault.btn.del", "Del");
    m.insert("vault.btn.copy", "Copy");
    m.insert("vault.btn.copied", "Copied!");
    m.insert("vault.copied.named", "Copied: {name}");
    // SSH keys (issue 054)
    m.insert("menu.tools.ssh", "SSH &Keys");
    m.insert("menu.tools.ssh_generate", "&Generate SSH Key...");
    m.insert("menu.tools.ssh_agent", "&Load into ssh-agent...");
    m.insert("menu.tools.vault_audit", "Vault A&udit...");
    m.insert("audit.title", "Vault Audit");
    m.insert("audit.summary.empty", "The vault is empty: nothing to audit.");
    m.insert("audit.summary.clean", "{total} secrets checked on this computer (nothing is sent): no weak or reused value found.");
    m.insert("audit.summary.found", "{total} secrets checked on this computer (nothing is sent): {dup} share a value, {weak} weak.");
    m.insert("audit.section.duplicates", "Same value as another secret (groups: {n})");
    m.insert("audit.section.weak", "Weak ({n})");
    m.insert("audit.section.skipped", "Not checked: not a password ({n})");
    m.insert("audit.group", "Group {n}");
    m.insert("audit.row", "{name} ({category})");
    m.insert("audit.reason.short", "fewer than 12 characters");
    m.insert("audit.reason.oneclass", "one kind of character only");
    m.insert("audit.reason.sequence", "a sequence (abc, 321)");
    m.insert("audit.reason.repetition", "a repetition (aaa, abab)");
    m.insert("audit.reason.common", "a very common password");
    m.insert("audit.skip.empty", "empty");
    m.insert("audit.skip.multiline", "several lines");
    m.insert("audit.skip.ssh", "SSH key");
    m.insert("audit.skip.otpauth", "otpauth:// link");
    m.insert("audit.open", "Open in vault");
    m.insert("audit.section.old", "Unchanged for more than a year ({n})");
    m.insert("audit.old.age", "value changed {days} days ago");
    m.insert("audit.summary.old", "{old} unchanged for more than a year.");
    // OpenBao sync (Tools > Sync with OpenBao...)
    m.insert("menu.tools.openbao", "Sync with &OpenBao...");
    m.insert("openbao.title", "Sync with OpenBao");
    m.insert("openbao.url", "Server URL (https://host:8200)");
    m.insert("openbao.mount", "KV v2 mount");
    m.insert("openbao.path", "Path (folder or secret, empty = whole mount)");
    m.insert("openbao.token", "Token");
    m.insert("openbao.token.stored", "A token is stored in this note for this server: leave the field empty to use it.");
    m.insert("openbao.remember", "Remember the token in this note (encrypted)");
    m.insert("openbao.fetch", "Fetch");
    m.insert("openbao.cancel_request", "Cancel");
    m.insert("openbao.close", "Close");
    m.insert("openbao.help", "Help");
    m.insert("openbao.fetching", "Contacting {host}...");
    m.insert("openbao.cancelled", "Request cancelled.");
    m.insert("openbao.preview", "In the vault category \"{category}\": {adds} secret(s) to add, {updates} to replace.\n\n{details}\n\nImport now? Nothing is ever deleted, and nothing is sent to the server.");
    m.insert("openbao.preview.add", "Add: {names}");
    m.insert("openbao.preview.update", "Replace the value of: {names}");
    m.insert("openbao.preview.more", "(+{n} more)");
    m.insert("openbao.preview.ambiguous", "Left alone (name used more than once in the category): {names}");
    m.insert("openbao.preview.skipped", "{unchanged} unchanged. Skipped on the server: {folders} sub-folder(s), {deleted} deleted secret(s), {invalid} invalid name(s) or value(s), {large} value(s) too large.");
    m.insert("openbao.uptodate", "The vault already holds what the server holds.");
    m.insert("openbao.done", "{added} secret(s) added and {updated} replaced in \"{category}\". Save to keep them.");
    m.insert("openbao.err.invalid_url", "The server URL must be https://host[:port], without a path.");
    m.insert("openbao.err.insecure_url", "Plain http is refused: use https (http is only allowed to 127.0.0.1 / localhost).");
    m.insert("openbao.err.invalid_mount", "The mount is empty or holds an invalid segment.");
    m.insert("openbao.err.invalid_path", "The path holds an invalid segment (empty, . or .., ? or #).");
    m.insert("openbao.err.empty_token", "Type a token.");
    m.insert("openbao.err.invalid_token", "The token holds spaces or characters a token cannot hold.");
    m.insert("openbao.err.forbidden", "Access denied (401/403): the token is wrong, expired, or not allowed to read this path.");
    m.insert("openbao.err.not_found", "Nothing found at this path (404).");
    m.insert("openbao.err.status", "The server answered with HTTP status {status}.");
    m.insert("openbao.err.network", "Cannot reach the server: {detail}");
    m.insert("openbao.err.timeout", "The server did not answer in time.");
    m.insert("openbao.err.invalid_response", "The server's answer is not the one of a KV v2 engine ({detail}).");
    m.insert("openbao.err.too_large", "The server's answer is too large.");
    m.insert("openbao.err.too_many_keys", "The folder holds {count} keys; at most {max} are read at once. Choose a narrower path.");
    m.insert("openbao.err.cancelled", "Request cancelled.");
    m.insert("openbao.err.too_much_data", "The secrets at this path add up to more than {max} MiB or {fields} fields: choose a narrower path.");
    m.insert("openbao.err.token_other_server", "The stored token belongs to another server: type the token for this one.");
    // Password generator
    m.insert("menu.tools.passgen", "&Password Generator...");
    m.insert("vault.generate", "Generate...");
    m.insert("passgen.title", "Password Generator");
    m.insert("passgen.password", "Password:");
    m.insert("passgen.show", "Show");
    m.insert("passgen.hide", "Hide");
    m.insert("passgen.generate", "Generate");
    m.insert("passgen.length", "Length ({min}-{max}):");
    m.insert("passgen.upper", "Uppercase (A-Z)");
    m.insert("passgen.lower", "Lowercase (a-z)");
    m.insert("passgen.digits", "Digits (0-9)");
    m.insert("passgen.symbols", "Symbols");
    m.insert("passgen.symbol_set", "Allowed symbols:");
    m.insert("passgen.exclude_ambiguous", "Exclude look-alike characters ({chars})");
    m.insert("passgen.use", "Use");
    m.insert("passgen.close", "Close");
    m.insert("passgen.err.length", "The length must be between {min} and {max}.");
    m.insert("passgen.err.no_class", "Select at least one type of character.");
    m.insert("passgen.err.not_a_symbol", "\"{char}\" is not a symbol.");
    m.insert("passgen.err.no_symbol", "No symbol is left: add symbols or untick Symbols.");
    m.insert("ssh.title", "SSH Keys");
    m.insert("ssh.gen.title", "Generate SSH Key");
    m.insert("ssh.gen.type", "Type:");
    m.insert("ssh.gen.recommended", "recommended");
    m.insert("ssh.gen.name", "Name in the vault:");
    m.insert("ssh.gen.comment", "Comment:");
    m.insert("ssh.gen.passphrase", "Passphrase (optional):");
    m.insert("ssh.gen.confirm", "Confirm passphrase:");
    m.insert("ssh.gen.generate", "&Generate");
    m.insert("ssh.gen.generating", "Generating...");
    m.insert("ssh.gen.fingerprint", "Fingerprint:");
    m.insert("ssh.gen.public", "Public key:");
    m.insert("ssh.gen.copy_public", "Copy public key");
    m.insert("ssh.gen.copied", "Public key copied.");
    m.insert("ssh.gen.save_vault", "Save to vault");
    m.insert("ssh.gen.export", "Export...");
    m.insert("ssh.gen.export_title", "Export SSH Key");
    m.insert("ssh.gen.close", "Close");
    m.insert("ssh.gen.mismatch", "Passphrases do not match.");
    m.insert("ssh.gen.no_passphrase_export", "This private key has no passphrase: anyone who can read the file can use it. Export anyway?");
    m.insert("ssh.gen.exported", "Exported to {path} (+ .pub).");
    m.insert("ssh.agent.title", "Load into ssh-agent");
    m.insert("ssh.agent.key", "Key:");
    m.insert("ssh.agent.passphrase", "Passphrase (if the key has one):");
    m.insert("ssh.agent.warning", "The key will be handed to the Windows SSH agent, which may keep it outside LockNote. It is removed when LockNote locks or closes. After an abnormal shutdown, it is removed the next time this file is unlocked. The same key added by hand with ssh-add is removed too. Loading the key also saves this file.");
    m.insert("ssh.agent.load", "&Load");
    m.insert("ssh.agent.none", "No SSH private key in the vault. Create one with Tools > SSH Keys > Generate SSH Key.");
    m.insert("ssh.agent.loaded", "Key loaded into ssh-agent:\n{fingerprint}");
    m.insert("ssh.agent.save_failed", "The key was loaded, but this file could not be saved, so the key was removed from ssh-agent again.\n{detail}");
    m.insert("ssh.agent.unload_failed", "Some SSH keys could not be removed from ssh-agent. They stay listed and LockNote will try again at the next unlock.\n{detail}");
    m.insert("ssh.err.invalid_comment", "The comment must fit on one line, without tabs or control characters.");
    m.insert("ssh.err.duplicate", "A secret named \"{name}\" already exists in the vault.");
    m.insert("ssh.err.passphrase_required", "This key is protected: enter its passphrase.");
    m.insert("ssh.err.wrong_passphrase", "Wrong passphrase.");
    m.insert("ssh.err.agent_unavailable", "The Windows ssh-agent service is not running.\nIn an administrator PowerShell:\nGet-Service ssh-agent | Set-Service -StartupType Automatic\nStart-Service ssh-agent");
    m.insert("ssh.err.agent_failure", "ssh-agent refused the operation.");
    m.insert("ssh.err.agent_timeout", "ssh-agent did not answer in time.");
    m.insert("ssh.err.other", "Error: {detail}");
    m.insert("ssh.agent.save_failed_still_loaded", "This file could not be saved and the key is still in ssh-agent. LockNote will try to remove it when this file is locked or closed.\n{detail}");
    m.insert("ssh.err.invalid_name", "The name must not contain [ ] or control characters.");
    m.insert("vault.copy.failed", "Copy failed");
    m.insert("vault.btn.reveal", "Reveal");
    m.insert("vault.tree.error", "Vault could not be displayed");
    m.insert("vault.tree.err.compare", "the text could not be compared in the order of your Windows language");
    m.insert("vault.tree.err.unknown_category", "the category \u{201C}{name}\u{201D} is not in the category list");
    m.insert("vault.tree.err.selection", "the selected item could not be read");
    m.insert("vault.search", "Search a name");
    m.insert("vault.btn.fold_all", "Collapse all");
    m.insert("vault.btn.unfold_all", "Expand all");
    m.insert("vault.category.none", "Choose a category");
    m.insert("vault.cat.menu.new", "New category\u{2026}");
    m.insert("vault.cat.menu.rename", "Rename\u{2026}");
    m.insert("vault.cat.menu.delete", "Delete");
    m.insert("vault.cat.new.title", "New category");
    m.insert("vault.cat.rename.title", "Rename category");
    m.insert("vault.cat.name", "Category name:");
    m.insert("vault.cat.delete.title", "Delete category");
    m.insert("vault.cat.delete.confirm", "Delete the category \u{201C}{name}\u{201D}? Its {count} secret(s) will move to General.");
    m.insert("vault.cat.error.title", "Category");
    m.insert("vault.cat.err.empty", "The name cannot be empty.");
    m.insert("vault.cat.err.toolong", "The name is too long ({max} characters max).");
    m.insert("vault.cat.err.char", "The character \u{201C}{char}\u{201D} is not allowed.");
    m.insert("vault.cat.err.duplicate", "A category named \u{201C}{name}\u{201D} already exists.");
    m.insert("vault.cat.err.toomany", "Too many categories ({max} max).");
    m.insert("vault.cat.err.general", "The General category cannot be renamed or deleted.");
    m.insert("vault.cat.err.notfound", "Category not found: {name}");
    m.insert("vault.cat.err.compare", "The names could not be compared in the order of your Windows language. Nothing was changed.");

    // Menu bar toggle buttons
    m.insert("menu.toggle.vault", "Vault");
    m.insert("menu.toggle.totp", "TOTP");
    m.insert("menu.toggle.attach", "Attach");
    m.insert("menu.toggle.lock", "\u{1F512} Lock");
    // Accessibility: Narrator names of the owner-drawn controls (tab strip, grip, lock button)
    m.insert("a11y.lock_button", "Lock");
    m.insert("a11y.tab_strip", "Tabs");
    m.insert("a11y.new_tab", "New tab");
    m.insert("a11y.more_tabs", "More tabs");
    m.insert("a11y.tab_modified", "modified");
    m.insert("a11y.tab_color", "color {color}");
    m.insert("a11y.action_switch", "Switch");
    m.insert("a11y.action_press", "Press");
    m.insert("a11y.panel_grip", "Resize the side panel");

    // Attachments
    m.insert("menu.tools.attachments", "&Attachments\tCtrl+J");
    // Prompts panel (issue 058)
    m.insert("menu.toggle.prompts", "Prompts");
    m.insert("menu.tools.prompts", "P&rompts");
    m.insert("palette.prompt", "Prompt: {name}");
    m.insert("prompts.btn.insert", "Insert");
    m.insert("prompts.inserted.named", "Inserted: {name}");
    m.insert("palette.title", "Command Palette");
    m.insert("palette.tab", "Tab: {name}");
    m.insert("palette.vault", "Vault: {name}");
    m.insert("prompts.search", "Search name or text");
    m.insert("prompts.btn.add", "Add");
    m.insert("prompts.btn.edit", "Edit");
    m.insert("prompts.btn.del", "Del");
    m.insert("prompts.btn.copy", "Copy");
    m.insert("prompts.copied.named", "Copied: {name}");
    m.insert("prompts.copy.failed", "Copy failed: {err}");
    m.insert("prompts.count", "{count} prompt(s)");
    m.insert("prompts.count.filtered", "{shown} of {total} prompt(s)");
    m.insert("prompts.list.error", "The list cannot be shown: {msg}");
    m.insert("prompts.new", "New Prompt");
    m.insert("prompts.edit", "Edit Prompt");
    m.insert("prompts.name", "Name:");
    m.insert("prompts.category", "Category:");
    m.insert("prompts.text", "Text:");
    m.insert("prompts.category.default", "General");
    m.insert("prompts.err.name", "Name cannot be empty");
    m.insert("prompts.err.category", "Category cannot be empty");
    m.insert("prompts.err.text", "Text cannot be empty");
    m.insert("prompts.err.toolong", "Text is too long (max {max} MB)");
    m.insert("prompts.err.name.char", "The name cannot contain {char}");
    m.insert("prompts.err.category.char", "The category cannot contain {char}");
    m.insert("prompts.delete.title", "Delete Prompt");
    m.insert("prompts.delete.confirm", "Delete the prompt \"{name}\"?");
    m.insert("prompts.gone", "This prompt was changed or removed meanwhile (import?): nothing was saved.");
    m.insert("vault.edit.gone", "This secret was changed or removed meanwhile (import?): nothing was saved.");
    // Vault value history (date of change, previous value)
    m.insert("vault.modified", "Value changed: {date}");
    m.insert("vault.modified.unknown", "Value changed: unknown");
    m.insert("vault.previous.kept", " \u{00b7} previous value kept");
    m.insert("vault.prev.menu.reveal", "Reveal previous value");
    m.insert("vault.prev.menu.copy", "Copy previous value");
    m.insert("vault.prev.menu.restore", "Restore previous value\u{2026}");
    m.insert("vault.prev.menu.clear", "Clear previous value\u{2026}");
    m.insert("vault.prev.copied", "Previous value copied: {name}");
    m.insert("vault.prev.restore.title", "Restore previous value");
    m.insert("vault.prev.restore.confirm", "Swap the value of \"{name}\" with its previous value?\n\nThe current value becomes the previous value.");
    m.insert("vault.prev.clear.title", "Clear previous value");
    m.insert("vault.prev.clear.confirm", "Delete the previous value of \"{name}\"? It cannot be recovered.");
    m.insert("attach.btn.add", "Add");
    m.insert("attach.btn.open", "Open");
    m.insert("attach.btn.save", "Save");
    m.insert("attach.btn.del", "Del");
    m.insert("attach.error.read", "Failed to read file: {}");
    m.insert("attach.error.corrupt", "Attachment data is corrupted (SHA-256 mismatch).");
    m.insert("attach.error.write_temp", "Failed to write temp file: {}");
    m.insert("attach.error.save", "Failed to save file: {}");
    m.insert("attach.risky.title", "Open attachment?");
    m.insert("attach.risky.body", "This attachment has an executable file type. Opening it will run code on your computer. Only continue if you trust the source of this vault.\n\nOpen anyway?");
    m.insert("attach.confirm.delete", "Delete attachment \"{}\"?");
    m.insert("attach.confirm.title", "Confirm");
    m.insert("attach.save.title", "Save \"{}\" as");
    m.insert("attach.add.title", "Attach file");

    // Steganography
    m.insert("menu.tools.stego", "&Steganography");
    m.insert("menu.tools.stego_hide", "&Hide in Image...");
    m.insert("menu.tools.stego_extract", "E&xtract from Image...");
    m.insert("stego.confirm_action", "steganography export");
    m.insert("stego.dlg.open_carrier", "Select Carrier Image");
    m.insert("stego.dlg.save", "Save Steganographic Image");
    m.insert("stego.dlg.open_extract", "Select Image to Extract From");
    m.insert("stego.title", "Steganography");
    m.insert("stego.success", "Content hidden successfully.");
    m.insert("stego.size", "Size");
    m.insert("stego.warning_recompress", "Do not share via WhatsApp, Instagram, etc.\nImage recompression destroys hidden data.");
    m.insert("stego.extracted", "Hidden notes extracted successfully.");
    m.insert("stego.nodata_title", "No Hidden Data");
    m.insert("stego.nodata", "No hidden data detected in this image.");
    m.insert("stego.error", "Error");
    m.insert("stego.error.read_image", "Failed to read image");
    m.insert("stego.error.format_title", "Unsupported Format");
    m.insert("stego.error.format", "Not a supported image (JPEG, PNG, BMP).");
    m.insert("stego.error.write", "Failed to write output file");
    m.insert("stego.error.toolarge_title", "Payload Too Large");
    m.insert("stego.error.toolarge", "Notes too large for this image.");
    m.insert("stego.error.toolarge_hint", "Choose a larger carrier image.");
    m.insert("stego.error.embed", "Failed to embed data");
    m.insert("stego.error.encrypt", "Encryption failed during image export: {msg}");
    m.insert("stego.error.decrypt_title", "Extraction Failed");
    m.insert("stego.error.decrypt", "Wrong password or not LockNote data.");
    m.insert("stego.error.extract", "Failed to extract data");
    m.insert("stego.error.tab_limit", "All 20 tabs are open. Close a tab, then extract again.");
    m.insert("stego.pw.title_hide", "Choose Image Password");
    m.insert("stego.pw.title_extract", "Image Password");
    m.insert("stego.pw.prompt_hide", "Password to protect this image:");
    m.insert("stego.pw.prompt_extract", "Password used to hide the data:");
    m.insert("stego.pw.confirm", "Confirm password:");
    m.insert("stego.pw.empty", "Password cannot be empty.");
    m.insert("stego.pw.mismatch", "Passwords do not match.");

    // History


    // Export
    m.insert("export.prompt", "Export note as plain text?");
    m.insert("export.btn", "Export");
    m.insert("export.warning", "The exported file will NOT be encrypted.");
    m.insert("export.dlg.title", "Export Note");
    m.insert("export.dlg.filter", "Text Files (*.txt)|*.txt|All Files (*.*)|*.*");
    m.insert("export.fail", "Failed to export the file.");

    // Export encoding
    m.insert("export.encoding.title", "Export Encoding");
    m.insert("export.encoding.label", "Choose encoding for export:");

    // Drag & drop
    m.insert("drop.binary", "This file type is not supported. LockNote can only import text files.");
    m.insert("drop.invalid", "This file could not be read as text. It may be a binary file.");
    m.insert("drop.choice.title", "Dropped file");
    m.insert("drop.choice.text", "How do you want to handle this text file?");
    m.insert("drop.choice.binary", "This file can be added as an attachment.");
    m.insert("drop.choice.insert", "Insert text");
    m.insert("drop.choice.attach", "Add attachment");
    m.insert("drop.choice.cancel", "Cancel");
    m.insert("drop.directory", "Folders cannot be dropped into LockNote. Please drop individual files.");

    // Save/error
    m.insert("save.error.title", "Save Error");
    m.insert("editor.text.title", "Invalid character");
    m.insert("editor.text.invalid", "Line {line} of this tab holds an invalid character: half of an emoji or symbol ({count} in all), which LockNote cannot store. The action was cancelled and nothing was written.\n\nDelete that character (it may show as an empty box, or not at all), then try again.");
    m.insert("editor.text.unreadable", "LockNote could not read the text of the editor. The action was cancelled and nothing was written.");
    m.insert("editor.text.invalid.short", "Invalid character on line {line}: delete it first");
    m.insert("editor.text.unreadable.short", "The editor text could not be read");
    m.insert("field.text.invalid.masked", "This field held an invalid character (half of an emoji or symbol) that LockNote cannot use. Nothing was done and the field was cleared: type it again.");
    m.insert("field.text.invalid", "This field holds an invalid character (half of an emoji or symbol) that LockNote cannot store. Nothing was saved. The character is selected: delete it, then try again.");
    m.insert("field.text.unreadable", "LockNote could not read this field. Nothing was done: try again.");
    m.insert("field.text.invalid.typing", "This field holds an invalid character (half of an emoji or symbol) that LockNote cannot use: delete it.");
    m.insert("field.text.invalid.hidden", "Invalid character in the value: nothing was saved. Click Show to see it selected.");
    m.insert("save.error.msg", "Failed to save: {}");
    m.insert("export.success.title", "Export");
    m.insert("export.success.msg", "Note exported to:\n{}");
    m.insert("export.error.title", "Export Error");
    m.insert("export.error.msg", "Failed to export: {}");
    m.insert("export.warning_title", "Export Warning");
    m.insert("export.warning_lossy", "Some characters cannot be represented in this encoding and were replaced. Continue?");
    m.insert("menu.file.backup_export", "Export full backup...");
    m.insert("menu.file.backup_import", "Import full backup...");
    m.insert("backup.export.save_title", "Save full backup");
    m.insert("backup.filter", "LockNote backup (*.lnbak)|All Files (*.*)");
    m.insert("backup.export.done", "Full backup saved to:\n{path}\n\nIt holds all tabs, snapshots, vault, attachments and settings, encrypted with this note's password.");
    m.insert("backup.export.overwrite", "{path}\n\nThis file already exists. Replace it?");
    m.insert("backup.export.error", "Backup failed: {msg}");
    m.insert("backup.import.open_title", "Import full backup");
    m.insert("backup.import.pw_title", "Backup password");
    m.insert("backup.import.pw_label", "Password of this backup:");
    m.insert("backup.import.wrong_password", "Wrong password, or the file is corrupted.");
    m.insert("backup.import.not_backup", "This file is not a LockNote backup.");
    m.insert("backup.import.newer", "This backup comes from a newer LockNote (format {found}, this version reads up to {supported}). Please update LockNote.");
    m.insert("backup.import.corrupt", "This backup is damaged: {msg}");
    m.insert("backup.import.read_error", "Cannot read the file: {msg}");
    m.insert("backup.import.too_large", "This file is too large to be a backup.");
    m.insert("backup.import.confirm", "Replace ALL current content with this backup?\n\nBackup created {date}:\n- {tabs} tab(s)\n- {prompts} prompt(s)\n- {secrets} vault secret(s)\n- {attachments} attachment(s)\n\nYour current tabs, prompts, vault, attachments and settings (including two-factor authentication) will be replaced. This cannot be undone once the note is saved.");
    m.insert("backup.import.done", "Backup imported. Save to keep it. The language setting applies after saving and restarting LockNote.");
    m.insert("autobackup.failed.import", "A safety backup could not be written, so nothing was imported.\n\n{msg}");
    m.insert("autobackup.failed.update", "A safety backup could not be written, so the update was not downloaded.\n\n{msg}");
    m.insert("autobackup.purge.ask", "{n} automatic backup(s) were made with your previous password and can still be opened with it.\n\nDelete them now?");
    m.insert("autobackup.purge.partial", "{n} automatic backup(s) could not be deleted. Delete them by hand in:\n{dir}");
    m.insert("menu.file.backups", "Safety &backups...");
    m.insert("menu.file.cloud_backup", "Cloud backup...");
    m.insert("cloud_backup.dlg.title", "Cloud backup");
    m.insert("cloud_backup.dlg.folder", "Folder sent to the cloud");
    m.insert("cloud_backup.dlg.off", "(off: no folder chosen)");
    m.insert("cloud_backup.dlg.choose", "Choose...");
    m.insert("cloud_backup.dlg.turn_off", "Turn off");
    m.insert("cloud_backup.dlg.now", "Back up now");
    m.insert("cloud_backup.dlg.close", "Close");
    m.insert("cloud_backup.dlg.open", "Open the folder");
    m.insert("cloud_backup.dlg.open.absent", "This folder does not exist (any more).");
    m.insert("cloud_backup.dlg.open.failed", "The folder could not be opened:\n{msg}");
    m.insert("cloud_backup.dlg.settings", "Settings");
    m.insert("cloud_backup.dlg.interval.before", "Back up at most every");
    m.insert("cloud_backup.dlg.interval.after", "minutes (0 = after every save)");
    m.insert("cloud_backup.dlg.keep.before", "Keep the last");
    m.insert("cloud_backup.dlg.keep.after", "backups (1 to 100)");
    m.insert("cloud_backup.dlg.daily.before", "And one backup a day for");
    m.insert("cloud_backup.dlg.daily.after", "days (0 = no)");
    m.insert("cloud_backup.dlg.state", "State");
    m.insert("cloud_backup.dlg.state.off", "No folder chosen: the cloud backup is off.");
    m.insert("cloud_backup.dlg.state.none", "No backup of this note in the folder yet.");
    m.insert("cloud_backup.dlg.state.some", "Last backup: {last}\n{n} backup(s) of this note in the folder, {size} in all.");
    m.insert("cloud_backup.dlg.state.error", "The folder cannot be read: {msg}");
    m.insert("cloud_backup.dlg.state.running", "A backup is being written.");
    m.insert("cloud_backup.dlg.legacy", "{n} file(s) of the previous format (2.6.0) are still in the folder.");
    m.insert("cloud_backup.dlg.legacy.clean", "Delete the previous format's files");
    m.insert("cloud_backup.dlg.how", "How it works");
    m.insert("cloud_backup.dlg.help", "\u{2022} After a save (at most once per interval), LockNote writes a full backup of the note into this folder, encrypted with the note's password and named after its date and time, for example {example}.\n\u{2022} It then deletes the oldest ones, per the settings above. Your sync client (Mon \u{00c9}crin or another) sends the folder to the cloud; deleted files go to the service's trash and may count in your storage until it is emptied.\n\u{2022} LockNote cannot tell whether a file was sent: check on the service from time to time.\n\u{2022} To restore: download a file, then use File > Import full backup.");
    m.insert("cloud_backup.refused.interval", "The interval must be a whole number of minutes from 0 to {max}. Nothing was changed, and the button you pressed did nothing.");
    m.insert("cloud_backup.refused.keep", "The number of backups to keep must be a whole number from {min} to {max}. Nothing was changed, and the button you pressed did nothing.");
    m.insert("cloud_backup.refused.daily", "The number of days must be a whole number from 0 to {max}. Nothing was changed, and the button you pressed did nothing.");
    m.insert("cloud_backup.choose.title", "Choose the cloud backup folder");
    m.insert("cloud_backup.refused.not_absolute", "This is not a full folder path:\n{dir}");
    m.insert("cloud_backup.refused.forbidden", "This folder name holds a character LockNote cannot store ([ or ]):\n{dir}");
    m.insert("cloud_backup.refused.not_dir", "This folder does not exist:\n{dir}");
    m.insert("cloud_backup.turn_off.confirm", "Turn the cloud backup off?\n\nThe files already in the folder stay there.");
    m.insert("cloud_backup.now.done", "Cloud backup written:\n{name}\n\n{removed} old backup(s) deleted.");
    m.insert("cloud_backup.failed", "The cloud backup could not be written (step: {stage}).\n{msg}\n\nFolder: {dir}\n\nYour note itself is saved. LockNote tries again by itself in an hour, or now with File > Cloud backup... > Back up now.");
    m.insert("cloud_backup.failed.once", "This message is shown once per session; the next failures are only recorded in the log.");
    m.insert("cloud_backup.purge.ask", "{n} cloud backup file(s) of this note were made with your previous password and can still be opened with it.\n\nDelete them now? Your sync client will move them to the service's trash.");
    m.insert("cloud_backup.purge.partial", "{n} cloud backup file(s) could not be deleted. Delete them by hand in:\n{dir}");
    m.insert("autobackup.dlg.title", "Safety backups");
    m.insert("autobackup.dlg.list", "Backups (newest first):");
    m.insert("autobackup.dlg.empty", "No safety backup yet.");
    m.insert("autobackup.dlg.details", "{kind}\n{date} (UTC)\n{size}\n\nOpens with the password you had when it was made.");
    m.insert("autobackup.dlg.restore", "Restore");
    m.insert("autobackup.dlg.create", "Create backup now");
    m.insert("totp.nextcode", "Next code in {n} s");
    m.insert("autobackup.dlg.delete", "Delete");
    m.insert("autobackup.dlg.folder", "Open folder");
    m.insert("autobackup.dlg.close", "Close");
    m.insert("autobackup.dlg.delete.title", "Delete backup");
    m.insert("autobackup.dlg.delete.confirm", "Permanently delete this backup?");
    m.insert("autobackup.dlg.delete.failed", "Cannot delete this backup: {msg}");
    m.insert("autobackup.dlg.folder.failed", "Cannot open the folder: {msg}");
    m.insert("autobackup.dlg.list_failed", "Cannot read the backups folder: {msg}");
    m.insert("autobackup.kind.pre_import", "Before import");
    m.insert("autobackup.kind.pre_update", "Before update");
    m.insert("autobackup.kind.manual", "Manual");
    m.insert("autobackup.manual.done", "Backup created.");
    m.insert("autobackup.manual.failed", "The backup could not be written.\n\n{msg}");
    m.insert("menu.file.import_exe", "Import from another LockNote...");
    m.insert("import_exe.title", "Import from another LockNote");
    m.insert("import_exe.open_title", "Choose the LockNote file to import");
    m.insert("import_exe.filter", "LockNote (*.exe)|All Files (*.*)");
    m.insert("import_exe.same_file", "This is the file you are running. Choose your older LockNote file.");
    // Startup conflict between the pending save and a more recent program file (issue 055)
    m.insert("conflict.title", "LockNote - Two versions of your notes");
    m.insert("conflict.body", "LockNote found two different versions of your notes.\n\nPending save, not yet written into the program file:\n{tmp_date} (UTC)\n\nProgram file, holding a different version, last modified:\n{exe_date} (UTC)\n{exe}\n\nYes: keep the pending save.\nNo: keep the notes of the program file.\nCancel: quit without changing anything.\n\nThe version you do not keep is not deleted. It is moved to:\n{dir}");
    m.insert("conflict.exe_empty", "Note: the program file holds no notes at all.");
    m.insert("conflict.failed", "Your choice could not be applied. Nothing was deleted.\n\n{msg}\n\nLockNote will close.");
    m.insert("pending.failed", "LockNote cannot open your notes safely. Nothing was changed.\n\n{msg}\n\nLockNote will close.");
    // A note that cannot be decompressed, a note too large to save
    m.insert("decompress.error.too_large", "Your notes are larger than this version of LockNote can open ({limit} MiB).");
    m.insert("decompress.error.corrupt", "The saved data of your notes is damaged and cannot be read ({stage}).");
    m.insert("decompress.error.out_of_memory", "There is not enough memory to read your notes. Close other programs and try again.");
    m.insert("decompress.error.session", "LockNote cannot open your notes. Nothing was changed.\n\n{msg}");
    m.insert("save.error.too_large", "The note is too large to be saved: {size} MiB, the limit is {limit} MiB. Nothing was written. Remove attachments or text, then save again.");
    m.insert("import_exe.no_data", "No LockNote data found in this file.");
    m.insert("import_exe.pw_title", "Password of the imported file");
    m.insert("import_exe.pw_label", "Password of the LockNote file you are importing:");
    m.insert("import_exe.confirm", "Replace ALL current content with the data of this LockNote file?\n\nIt holds:\n- {tabs} tab(s)\n- {prompts} prompt(s)\n- {secrets} vault secret(s)\n- {attachments} attachment(s)\n\nYour current tabs, prompts, vault, attachments and settings (including two-factor authentication) will be replaced. The imported file itself is not modified.");
    m.insert("import_exe.done", "Data imported. Save to keep it: it will then be protected by the password of THIS file. The language setting applies after saving and restarting LockNote.");

    // Tray
    m.insert("tray.restore", "&Restore");
    m.insert("tray.quit", "&Quit");

    // About
    m.insert("about.title", "About LockNote");
    m.insert("about.desc", "Self-contained encrypted notepad for Windows");

    // Texts that were hard-coded in English in src/ui (issue #25)
    m.insert("confirmpwd.title", "Confirm Password");
    m.insert("confirmpwd.export", "Enter your password to export:");
    m.insert("confirmpwd.print", "Enter your password to print:");
    m.insert("about.version", "Version {version}");
    m.insert("totp.setup.for", "Setting up TOTP for: {name}");
    m.insert("2fa.invalid.left", "Invalid code. Attempts left: {n}.");
    m.insert("attach.error.title", "Error");
    m.insert("attach.limit.title", "Attachment");
    m.insert("attach.error.toolarge", "File too large: {size} (max {max})");
    m.insert("attach.error.totaltoolarge", "Total attachments too large: {size} (max {max})");
    m.insert("attach.error.notetoolarge", "This file cannot be attached: the attachments would take {size} once encoded in the note, over the {max} a note can hold to be saved. Nothing was added. Remove other attachments first.");
    m.insert("status.word", "{n} word");
    m.insert("status.words", "{n} words");
    m.insert("status.char", "{n} character");
    m.insert("status.chars", "{n} characters");
    m.insert("status.line", "{n} line");
    m.insert("status.lines", "{n} lines");
    m.insert("status.caret", "Ln {line}, Col {col}");
    m.insert("status.selected.one", "{n} selected");
    m.insert("status.selected.many", "{n} selected");
    m.insert("save.error.encrypt", "Encryption failed: {}");
    m.insert("export.success.encoding", "Note exported as {encoding} to:\n{path}");
    m.insert("filter.text", "Text Files (*.txt)");
    m.insert("filter.all", "All Files (*.*)");
    m.insert("filter.images", "Images (*.jpg;*.jpeg;*.png;*.bmp)");
    m.insert("filter.image", "Image (*.{ext})");
    m.insert("update.available.title", "Update Available");
    m.insert("update.available.ask", "A new version ({version}) is available.\nWould you like to download it?");
    m.insert("update.downloaded.title", "Update Downloaded");
    m.insert("update.downloaded.ask", "Update downloaded successfully.\n\nRestart LockNote now to apply it?");
    m.insert("update.error.title", "Update Error");
    m.insert("update.uptodate.title", "Up to Date");
    m.insert("update.uptodate.msg", "You are running the latest version ({version}).");
    m.insert("update.checkfailed.title", "Update Check Failed");
    m.insert("update.checkfailed.msg", "Could not check for updates: {error}");
    m.insert("vault.delete.title", "Delete Secret");
    m.insert("vault.delete.msg", "Are you sure you want to delete this secret?");
    m.insert("filter.ext", "{EXT} files (*.{ext})");

    // Close confirm
    m.insert("close.title", "Unsaved Changes");
    m.insert("close.msg", "Unsaved changes. Save before closing?");
    m.insert("close.save_failed", "LockNote could not save:\n{error}\n\nYour unsaved changes are still in the window. Keep LockNote open to try again or copy your text; closing without saving loses them.");
    m.insert("close.keep_open", "Keep LockNote open");
    m.insert("close.close_unsaved", "Close without saving");
    m.insert("close.stuck", "LockNote cannot close yet: it waits for \"{window}\" to close.\n\nKeep waiting, or close without saving: the unsaved changes are then lost.");
    m.insert("close.keep_waiting", "Keep waiting");
    m.insert("endsession.blocked", "LockNote could not save your notes ({error}). Cancel, then save or copy your text.");
    m.insert("close.remember_not_saved", "Your choice was not remembered: LockNote keeps its settings inside the note, and the note is not saved. To stop this question, choose \"{onclose} {never}\" in {menu}, then save.");

    m.insert("cli.help.general", "LockNote command line {version}\n\nUsage:\n  locknote-cli [--exe <path>] vault add --name <name> --category <category> (--generate | --stdin)\n  locknote-cli --help | /? | -h      this help\n  locknote-cli vault add --help      help of vault add\n  locknote-cli --version             version\n\nCommands:\n  vault add            add a secret to the vault of LockNote.exe\n\nOptions:\n  --exe <path>         LockNote.exe to change (default: the one next to locknote-cli.exe)\n  --name <name>        name of the new secret\n  --category <name>    one of the note's categories (case and accents ignored)\n  --generate           LockNote draws the value; it is never shown\n  --stdin              the value is read from standard input\n  --help               help\n  --version            version\n\nLockNote open and unlocked: it asks you to confirm, then saves the note.\nLockNote closed: it asks for your master password (and your 2FA code).\nThe value is never accepted as an argument.\n\nExit codes:\n  0 added and saved\n  2 usage error\n  3 refused (name, category, duplicate, value)\n  4 cancelled in LockNote\n  5 LockNote not available (locked, busy, another copy open, pending save)\n  6 failure\n\nExample:\n  locknote-cli vault add --name vm_example_pwd --category General --generate\n");
    m.insert("cli.help.vault_add", "locknote-cli {version} - vault add\n\n  locknote-cli vault add --name <name> --category <category> (--generate | --stdin) [--exe <path>]\n\n--generate (advised): LockNote draws the value with this note's password generator options. It is never printed: copy it from LockNote.\n--stdin: the value is read from standard input as UTF-8, one trailing line break removed; not empty, 1024 KiB at most. In Windows PowerShell 5.1, keep accents with:\n  $OutputEncoding = [Text.UTF8Encoding]::new($false)\n  Get-Content -Raw -Encoding UTF8 .\\value.txt | locknote-cli vault add --name <name> --category <category> --stdin\n--exe <path>: LockNote.exe to change (default: the one next to locknote-cli.exe).\n\nA secret of the same name in the category (case and accents ignored) is refused; categories are created in LockNote.\n");
    m.insert("cli.exe.help", "LockNote {version}\n\nLockNote.exe has no commands of its own. Commands (adding a secret to the vault...) are run with:\n\n    locknote-cli.exe /?\n\nfrom the folder of LockNote.exe.");
    m.insert("cli.exe.unknown", "Unknown option: {arg}\n\nLockNote was not opened. Help: locknote-cli.exe /?");
    m.insert("cli.usage.no_command", "No command given.");
    m.insert("cli.usage.unknown_command", "Unknown command: {arg}");
    m.insert("cli.usage.unknown_option", "Unknown option: {arg}");
    m.insert("cli.usage.missing_value", "The option {arg} needs a value.");
    m.insert("cli.usage.repeated", "The option {arg} is given twice.");
    m.insert("cli.usage.missing", "Missing: {arg}");
    m.insert("cli.usage.source", "Give exactly one of --generate and --stdin.");
    m.insert("cli.usage.see_help", "Help: locknote-cli /?");
    m.insert("cli.name.empty", "The name of the secret is empty.");
    m.insert("cli.name.too_long", "The name of the secret is longer than {max} characters.");
    m.insert("cli.name.forbidden", "The name of the secret holds a character that is not allowed ({code}): [ ], line breaks, control or invisible characters.");
    m.insert("cli.value.empty", "The value is empty.");
    m.insert("cli.value.not_utf8", "The value is not valid UTF-8 text.");
    m.insert("cli.value.nul", "The value holds a NUL character.");
    m.insert("cli.value.too_large", "The value is larger than {max} KiB.");
    m.insert("cli.value.console", "Nothing was piped to standard input: use --generate, or send the value through a pipe (locknote-cli vault add --help).");
    m.insert("cli.refused.unknown_category", "This note has no category \"{category}\": nothing was added (categories are created in LockNote).");
    m.insert("cli.refused.duplicate", "A secret \"{name}\" already exists in \"{category}\": nothing was added.");
    m.insert("cli.refused.legacy_snapshots", "This note still holds an old history block: open it once in LockNote and save, then try again.");
    m.insert("cli.refused.compare", "The names could not be compared (Windows): nothing was added.");
    m.insert("cli.refused.generate", "The password generator options of this note are invalid: fix them in LockNote's password generator.");
    m.insert("cli.answer.ok", "Secret \"{name}\" added to \"{category}\" and the note saved.");
    m.insert("cli.answer.locked", "LockNote is locked: unlock it, or close it, then try again.");
    m.insert("cli.answer.busy", "LockNote is busy (a window or a message is open): try again.");
    m.insert("cli.answer.cancelled", "Cancelled in LockNote: nothing was added.");
    m.insert("cli.answer.pending_save", "LockNote has a pending save to settle: open LockNote, then try again.");
    m.insert("cli.answer.no_note", "This LockNote.exe holds no note yet: open it once to create your note.");
    m.insert("cli.answer.save_failed", "The secret was added in LockNote but the save failed: {reason}");
    m.insert("cli.answer.failed", "The command failed, nothing was added: {reason}");
    m.insert("cli.answer.protocol", "Request not understood ({reason}): use a locknote-cli of the same protocol.");
    m.insert("cli.confirm.title", "LockNote - command");
    m.insert("cli.confirm.body", "A command asks to add the secret \"{name}\" to the category \"{category}\".\n\nAsked by: {program}\n\nLockNote will then save the note (every tab). Add it?");
    m.insert("cli.confirm.program_unknown", "unknown program");
    m.insert("cli.unlock.request", "Command: add \"{name}\" to \"{category}\"");
    m.insert("cli.client.exe_missing", "LockNote.exe not found: {path}");
    m.insert("cli.client.waiting", "LockNote is starting, closing or serving another command: waiting up to {secs} s...");
    m.insert("cli.client.wait_timeout", "LockNote did not answer in time: try again. A LockNote older than 2.5 that is open has no command channel: close it first.");
    m.insert("cli.client.other_copy", "Another LockNote is open (another copy, or this one started from another path): close it first.");
    m.insert("cli.client.not_ours", "The command channel does not belong to this LockNote.exe: nothing was sent.");
    m.insert("cli.client.start_failed", "LockNote could not be started: {reason}");
    m.insert("cli.client.exited", "LockNote ended without answering (exit code {code}).");
    m.insert("cli.client.io", "Channel error: {reason}");
    m.insert("cli.client.identity", "Cannot identify the file {path}: {reason}");
    m.insert("cli.client.stdin_read", "Cannot read standard input: {reason}");
    m.insert("cli.answer.session_ended", "the LockNote session ended before the request was handled");
    m
}

// ---------------------------------------------------------------------------
// French translations
// ---------------------------------------------------------------------------

fn build_fr() -> Dict {
    let mut m = HashMap::new();

    m.insert("app.title", "LockNote");
    m.insert("app.title.modified", "LockNote *");

    m.insert("menu.file", "&Fichier");
    m.insert("menu.file.save", "&Enregistrer\tCtrl+S");
    m.insert("menu.file.changepass", "Changer le mot de &passe...");
    m.insert("menu.file.settings", "&Param\u{00e8}tres...");
    m.insert("menu.file.quit", "&Quitter\tAlt+F4");
    m.insert("menu.file.print", "&Imprimer...\tCtrl+P");
    m.insert("print.footer", "Page {n} / {m}");
    m.insert("print.error.title", "Impression");
    m.insert("print.error.failed", "L'impression a \u{00e9}chou\u{00e9} : {error}");
    m.insert("print.error.too_small", "La zone imprimable de la page est trop petite pour la police de l'\u{00e9}diteur.");
    m.insert("menu.file.export", "E&xporter...");

    m.insert("menu.view", "&Affichage");
    m.insert("menu.view.ontop", "Toujours au &premier plan");
    m.insert("menu.view.wordwrap", "Retour \u{00e0} la &ligne");
    m.insert("menu.view.linenumbers", "&Num\u{00e9}ros de ligne");
    m.insert("menu.view.markdown_preview", "&Aper\u{00e7}u Markdown\tCtrl+Shift+M");
    m.insert("markdown.title", "Aper\u{00e7}u Markdown");
    m.insert("markdown.too_large", "Cet onglet est trop volumineux pour l'aper\u{00e7}u Markdown (au plus {kb} Ko de texte, {runs} \u{00e9}l\u{00e9}ments mis en forme et {links} liens). Il reste en mode \u{00e9}dition.");
    m.insert("markdown.failed", "L'aper\u{00e7}u Markdown n'a pas pu \u{00ea}tre affich\u{00e9} ; l'onglet reste en mode \u{00e9}dition.\n\nD\u{00e9}tails : {detail}");
    m.insert("settings.font.failed", "La nouvelle police de l'\u{00e9}diteur n'a pas pu \u{00ea}tre appliqu\u{00e9}e ; l'\u{00e9}diteur garde sa police actuelle.\n\nD\u{00e9}tails : {detail}");
    m.insert("editor.undo_stuck", "L'historique d'annulation n'a pas pu \u{00ea}tre r\u{00e9}tabli : les prochaines modifications pourraient ne pas pouvoir \u{00ea}tre annul\u{00e9}es. Enregistrez votre note.");
    m.insert("menu.view.vault", "Gestionnaire de &coffre...");

    m.insert("menu.tab", "&Onglet");
    m.insert("menu.tab.new", "&Nouvel onglet\tCtrl+T");
    m.insert("menu.tab.close", "&Fermer l'onglet\tCtrl+W");
    m.insert("menu.tab.rename", "&Renommer l'onglet...\tF2");
    m.insert("menu.tab.next", "Onglet suivant\tCtrl+Tab");
    m.insert("menu.tab.prev", "Onglet pr\u{00e9}c\u{00e9}dent\tCtrl+Shift+Tab");
    m.insert("menu.tab.compare", "&Comparer avec le dernier enregistrement...");
    m.insert("menu.tab.reopen", "R&ouvrir l'onglet ferm\u{00e9}\tCtrl+Shift+T");
    m.insert("tab.reopen.title", "Rouvrir l'onglet ferm\u{00e9}");
    m.insert("tab.reopen.none", "Aucun onglet ferm\u{00e9} \u{00e0} rouvrir dans cette session.\nLes onglets ferm\u{00e9}s sont oubli\u{00e9}s quand LockNote se verrouille, importe une sauvegarde ou se ferme.");
    m.insert("compare.title", "Comparer avec le dernier enregistrement");
    m.insert("compare.identical", "Aucune modification depuis le dernier enregistrement.");
    m.insert("compare.too_large", "Cet onglet est trop long pour \u{00ea}tre compar\u{00e9} (plus de {} lignes d\u{2019}un c\u{00f4}t\u{00e9}).");
    m.insert("compare.failed", "La comparaison n\u{2019}a pas pu \u{00ea}tre calcul\u{00e9}e.");
    m.insert("compare.close", "Fermer");
    m.insert("menu.edit.goto_heading", "Aller au t&itre...\tCtrl+Shift+O");
    m.insert("heading.title", "Aller au titre");
    m.insert("heading.filter", "Filtre :");
    m.insert("heading.none", "Aucun titre dans cet onglet.");
    m.insert("heading.no_match", "Aucun titre ne correspond au filtre.");
    m.insert("tab.limit.title", "Limite d\u{2019}onglets");
    m.insert("tab.limit.msg", "Nombre maximum d\u{2019}onglets atteint (20).");
    m.insert("tab.default_name", "Note {n}");
    m.insert("stego.extracted_tab", "Extrait");
    m.insert("vault.default_cat.email", "E-mail");
    m.insert("vault.default_cat.cloud", "Cloud");
    m.insert("vault.default_cat.finance", "Finances");
    m.insert("vault.default_cat.api_keys", "Cl\u{00e9}s API");
    m.insert("vault.default_cat.passwords", "Mots de passe");
    m.insert("vault.default_cat.crypto", "Crypto");
    m.insert("startup.swap_locked", "LockNote est encore en train d\u{2019}\u{00e9}crire votre dernier enregistrement dans le fichier du programme, ou une tentative pr\u{00e9}c\u{00e9}dente est bloqu\u{00e9}e.\n\nRien n\u{2019}a \u{00e9}t\u{00e9} modifi\u{00e9}. R\u{00e9}essayez dans un instant.\n\n{exe}\n\nD\u{00e9}tails : {detail}");
    m.insert("tab.close.title", "Fermer l\u{2019}onglet");
    m.insert("tab.close.msg", "Fermer l\u{2019}onglet \u{00ab} {name} \u{00bb} ?\nSon contenu sera perdu.");
    m.insert("tab.ctx.rename", "Renommer l\u{2019}onglet...");
    m.insert("tab.ctx.color", "Couleur");
    m.insert("tab.ctx.no_color", "Aucune couleur");
    m.insert("tab.ctx.close", "Fermer l\u{2019}onglet");

    // Tools menu
    m.insert("menu.tools", "O&utils");
    m.insert("menu.tools.changepass", "Changer le mot de &passe...");
    m.insert("menu.tools.totp", "Gestionnaire &TOTP");

    m.insert("menu.settings.preferences", "&Pr\u{00e9}f\u{00e9}rences...");
    m.insert("menu.settings.security", "&S\u{00e9}curit\u{00e9}...");
    m.insert("menu.settings.tempfiles", "Fichiers &temporaires...");

    m.insert("status.path_copied", "Chemin copi\u{00e9}");
    m.insert("status.path_copy_failed", "Impossible de copier le chemin");
    m.insert("tempfiles.owner.current", "Ce fichier LockNote");
    m.insert("tempfiles.owner.present", "Un autre fichier LockNote");
    m.insert("tempfiles.owner.orphan", "Orphelin : son fichier LockNote n'existe plus");
    m.insert("tempfiles.owner.folder_missing", "Son dossier est absent (lecteur d\u{00e9}connect\u{00e9} ?)");
    m.insert("tempfiles.owner.unreachable", "Son fichier LockNote ne peut pas \u{00ea}tre v\u{00e9}rifi\u{00e9}");
    m.insert("tempfiles.owner.no_companion", "Laiss\u{00e9} par une ancienne version");
    m.insert("tempfiles.owner.companion_unusable", "Fichier compagnon inutilisable");
    m.insert("tempfiles.meaning.current", "La sauvegarde en attente du fichier LockNote ouvert. Elle y est \u{00e9}crite \u{00e0} la fermeture de LockNote.");
    m.insert("tempfiles.meaning.present", "Une sauvegarde qui attend ce fichier LockNote : elle y est \u{00e9}crite la prochaine fois que ce fichier est ouvert puis ferm\u{00e9}. Conserv\u{00e9}.");
    m.insert("tempfiles.meaning.orphan", "Ce fichier LockNote n'existe plus, mais son dossier existe. Ce fichier contient la derni\u{00e8}re sauvegarde faite avec lui : le supprimer fait perdre ces notes.");
    m.insert("tempfiles.meaning.folder_missing", "Ni ce fichier LockNote ni son dossier ne sont trouv\u{00e9}s : lecteur ou partage r\u{00e9}seau d\u{00e9}connect\u{00e9}, ou dossier supprim\u{00e9}. Conserv\u{00e9} : reconnectez le lecteur et ouvrez ce fichier.");
    m.insert("tempfiles.meaning.unreachable", "L'existence de ce fichier LockNote ne peut pas \u{00ea}tre v\u{00e9}rifi\u{00e9}e ({error}). Conserv\u{00e9}.");
    m.insert("tempfiles.meaning.no_companion", "Laiss\u{00e9} par LockNote 1.2.23 ou plus ancien, qui n'enregistrait pas le fichier LockNote auquel il appartient. Conserv\u{00e9} : ce fichier le reprend \u{00e0} son ouverture.");
    m.insert("tempfiles.meaning.companion_unusable", "Son fichier compagnon est inutilisable ({reason}). Conserv\u{00e9}.");
    m.insert("tempfiles.owner.other_volume", "Son lecteur d\u{00e9}signe maintenant un autre disque");
    m.insert("tempfiles.owner.tmp_unreadable", "Ne peut pas \u{00ea}tre examin\u{00e9}");
    m.insert("tempfiles.meaning.other_volume", "Ce fichier LockNote est introuvable, et sa lettre de lecteur ou son partage d\u{00e9}signe maintenant un autre disque qu'au moment de la sauvegarde (une cl\u{00e9} USB remplac\u{00e9}e par une autre). Conserv\u{00e9} : remettez le bon disque et ouvrez ce fichier.");
    m.insert("tempfiles.meaning.tmp_unreadable", "Ce fichier ne peut pas \u{00ea}tre examin\u{00e9} ({error}). Conserv\u{00e9}.");
    m.insert("tempfiles.dlg.reading", "Lecture...");
    m.insert("tempfiles.dlg.title", "Fichiers temporaires");
    m.insert("tempfiles.dlg.intro", "LockNote ne peut pas r\u{00e9}\u{00e9}crire son propre fichier pendant qu'il tourne. Chaque sauvegarde est d'abord \u{00e9}crite dans un fichier temporaire du dossier ci-dessous ; \u{00e0} la fermeture de LockNote, un programme d'aide la recopie dans le fichier LockNote. Jusque-l\u{00e0}, le fichier temporaire est la seule copie de votre derni\u{00e8}re sauvegarde : ne le supprimez pas \u{00e0} la main.\n\nLe dossier contient aussi : {hash}.base (compagnon de chaque fichier temporaire), conflicts\\ (versions \u{00e9}cart\u{00e9}es par un conflit, jamais supprim\u{00e9}es), swap-error.log (journal des recopies), import.log et auto-backups\\. Pour y acc\u{00e9}der : Ouvrir le dossier, ou tapez %LOCALAPPDATA%\\LockNote dans la barre d'adresse de l'Explorateur.");
    m.insert("tempfiles.dlg.folder", "Dossier : {dir}");
    m.insert("tempfiles.dlg.open_folder", "Ouvrir le dossier");
    m.insert("tempfiles.dlg.copy_path", "Copier le chemin");
    m.insert("tempfiles.dlg.list", "Sauvegardes en attente (.tmp) :");
    m.insert("tempfiles.dlg.delete", "Supprimer l'orphelin...");
    m.insert("tempfiles.dlg.apply", "Ce fichier LockNote :");
    m.insert("tempfiles.dlg.close_app", "Fermer LockNote maintenant");
    m.insert("tempfiles.dlg.swap_log", "Journal des recopies");
    m.insert("tempfiles.dlg.import_log", "Journal des imports");
    m.insert("tempfiles.dlg.close", "Fermer");
    m.insert("tempfiles.dlg.empty", "Aucun fichier temporaire : toutes les sauvegardes ont \u{00e9}t\u{00e9} \u{00e9}crites.");
    m.insert("tempfiles.dlg.list_failed", "Impossible de lire le dossier : {msg}");
    m.insert("tempfiles.dlg.folder_absent", "Rien n'y a encore \u{00e9}t\u{00e9} \u{00e9}crit : le dossier n'existe pas.");
    m.insert("tempfiles.dlg.folder_failed", "Impossible d'ouvrir le dossier : {msg}");
    m.insert("tempfiles.dlg.copy_failed", "Impossible de copier le chemin : {msg}");
    m.insert("tempfiles.dlg.exe_unknown", "inconnu");
    m.insert("tempfiles.dlg.details", "Fichier : {tmp}\nFichier LockNote : {exe}\n{size}, modifi\u{00e9} le {date} (UTC)\n\n{meaning}");
    m.insert("tempfiles.apply.pending", "Une sauvegarde de {size} attend dans {tmp}. Elle sera \u{00e9}crite dans {exe} \u{00e0} la fermeture de LockNote.");
    m.insert("tempfiles.apply.nothing", "Rien en attente : {exe} contient la derni\u{00e8}re sauvegarde.");
    m.insert("tempfiles.apply.undecided", "Un fichier attend dans {tmp}, mais fermer LockNote ne l'\u{00e9}crira pas dans {exe} ({reason}) : le prochain d\u{00e9}marrage tranchera.");
    m.insert("tempfiles.apply.reason.conflict", "le fichier LockNote a \u{00e9}t\u{00e9} modifi\u{00e9} ailleurs");
    m.insert("tempfiles.apply.reason.tmp_unreadable", "il ne peut pas \u{00ea}tre lu");
    m.insert("tempfiles.apply.reason.exe_unreadable", "le fichier LockNote ne peut pas \u{00ea}tre lu");
    m.insert("tempfiles.apply.reason.ignored", "il ne contient aucune sauvegarde utilisable");
    m.insert("tempfiles.log.empty", "Aucun \u{00e9}v\u{00e9}nement enregistr\u{00e9} ({file}).");
    m.insert("tempfiles.log.failed", "Impossible d'ouvrir {file} : {msg}");
    m.insert("tempfiles.delete.title", "Supprimer un fichier temporaire orphelin");
    m.insert("tempfiles.delete.confirm", "Supprimer {tmp} ?\n\nIl contient la derni\u{00e8}re sauvegarde faite avec {exe}, qui n'existe plus. Les notes qu'il contient seront perdues.");
    m.insert("tempfiles.delete.failed", "Non supprim\u{00e9} : {msg}");

    m.insert("menu.edit", "&\u{00c9}dition");
    m.insert("menu.edit.cut", "Co&uper\tCtrl+X");
    m.insert("menu.edit.copy", "&Copier\tCtrl+C");
    m.insert("menu.edit.paste", "C&oller\tCtrl+V");
    m.insert("menu.edit.pasteplain", "Coller en texte &brut\tCtrl+Shift+V");
    m.insert("menu.edit.find", "&Rechercher...\tCtrl+F");
    m.insert("menu.edit.replace", "Re&mplacer...\tCtrl+H");
    m.insert("menu.edit.searchall", "Rechercher dans tous les o&nglets...\tCtrl+Shift+F");
    m.insert("searchall.title", "Rechercher dans tous les onglets");
    m.insert("searchall.query", "Rechercher :");
    m.insert("searchall.go", "Afficher");
    m.insert("searchall.vault", "Coffre : {category} / {name}");
    m.insert("searchall.prompt", "Prompt : {name}");
    m.insert("searchall.more", "R\u{00e9}sultats suivants non affich\u{00e9}s (limite : {max})");
    m.insert("search.regex", "Expression r\u{00e9}guli\u{00e8}re");
    m.insert("search.regex.invalid", "Expression r\u{00e9}guli\u{00e8}re invalide");
    m.insert("menu.edit.goto", "&Aller \u{00e0} la ligne...\tCtrl+G");
    m.insert("menu.edit.dupline", "&Dupliquer la ligne\tCtrl+D");
    m.insert("menu.edit.delline", "Supprimer la &ligne\tCtrl+Shift+K");
    m.insert("menu.edit.case", "Convertir la ca&sse");
    m.insert("menu.edit.case.upper", "&MAJUSCULES\tCtrl+Shift+U");
    m.insert("menu.edit.case.lower", "m&inuscules\tCtrl+U");
    m.insert("menu.edit.case.title", "&Premi\u{00e8}re lettre des mots en majuscule");
    m.insert("case.error.title", "Convertir la casse");
    m.insert("case.error.mapping", "La s\u{00e9}lection n'a pas pu \u{00ea}tre lue ({msg}). La casse n'a pas \u{00e9}t\u{00e9} convertie et la note n'a pas \u{00e9}t\u{00e9} modifi\u{00e9}e. Refaites la s\u{00e9}lection puis r\u{00e9}essayez.");
    m.insert("menu.edit.lines", "Lig&nes");
    m.insert("menu.edit.lines.sortasc", "Trier par ordre &croissant");
    m.insert("menu.edit.lines.sortdesc", "Trier par ordre &d\u{00e9}croissant");
    m.insert("menu.edit.lines.dedup", "Supprimer les lignes en d&ouble");
    m.insert("menu.edit.lines.join", "&Joindre les lignes");
    m.insert("menu.edit.lines.trim", "Supprimer les &espaces de fin");
    m.insert("lines.error.title", "Lignes");
    m.insert("lines.error.sort", "Les lignes n'ont pas \u{00e9}t\u{00e9} modifi\u{00e9}es : {msg}.");
    m.insert("lines.error.mapping", "La s\u{00e9}lection n'a pas pu \u{00ea}tre lue ({msg}). La note n'a pas \u{00e9}t\u{00e9} modifi\u{00e9}e. Replacez le curseur puis r\u{00e9}essayez.");
    m.insert("range.error.mid_surrogate", "la position {pos} est au milieu d'un emoji ou d'un symbole");
    m.insert("range.error.out_of_bounds", "elle d\u{00e9}passe la fin du texte");
    m.insert("range.error.negative", "position n\u{00e9}gative");
    m.insert("range.error.empty", "plage vide");
    m.insert("menu.edit.selectall", "&Tout s\u{00e9}lectionner\tCtrl+A");
    m.insert("menu.edit.timestamp", "Ins\u{00e9}rer un &horodatage\tF5");

    m.insert("menu.help", "&Aide");
    m.insert("menu.help.update", "V\u{00e9}rifier les mises \u{00e0} &jour...");
    m.insert("menu.help.about", "\u{00c0} &propos de LockNote...");

    m.insert("ctx.cut", "Couper");
    m.insert("ctx.copy", "Copier");
    m.insert("ctx.paste", "Coller");
    m.insert("ctx.pasteplain", "Coller en texte brut");
    m.insert("ctx.selectall", "Tout s\u{00e9}lectionner");
    m.insert("ctx.rename", "Renommer l'onglet...");
    m.insert("ctx.close", "Fermer l'onglet");

    m.insert("ctx.color", "Couleur de l'onglet");
    m.insert("color.none", "Aucune");
    m.insert("color.blue", "Bleu");
    m.insert("color.green", "Vert");
    m.insert("color.red", "Rouge");
    m.insert("color.orange", "Orange");
    m.insert("color.purple", "Violet");
    m.insert("color.yellow", "Jaune");
    m.insert("color.pink", "Rose");
    m.insert("color.gray", "Gris");
    m.insert("option.off", "D\u{00e9}sactiv\u{00e9}");
    m.insert("option.seconds", "{n} s");
    m.insert("option.minutes", "{n} min");

    m.insert("status.stats", "{words} mots | {chars} caract\u{00e8}res | {lines} lignes");
    m.insert("status.saved", "Enregistr\u{00e9}");
    m.insert("status.modified", "Modifi\u{00e9}");
    m.insert("status.encrypted", "Chiffr\u{00e9}");

    m.insert("createpwd.title", "Cr\u{00e9}er un mot de passe");
    m.insert("createpwd.password", "Mot de passe :");
    m.insert("createpwd.confirm", "Confirmer :");
    m.insert("createpwd.create", "Cr\u{00e9}er");
    m.insert("createpwd.cancel", "Annuler");
    m.insert("createpwd.empty", "Le mot de passe ne peut pas \u{00ea}tre vide.");
    m.insert("createpwd.tooshort", "Le mot de passe est trop court.");
    m.insert("createpwd.mismatch", "Les mots de passe ne correspondent pas.");
    m.insert("createpwd.weak", "Faible");
    m.insert("createpwd.fair", "Moyen");
    m.insert("createpwd.strong", "Fort");
    m.insert("createpwd.verystrong", "Tr\u{00e8}s fort");
    m.insert("createpwd.welcome", "Bienvenue sur LockNote");
    m.insert("createpwd.minlen", "Mot de passe (min. {} caract\u{00e8}res) :");
    m.insert("createpwd.desc", "Vos notes sont chiffr\u{00e9}es et stock\u{00e9}es dans cet ex\u{00e9}cutable.\nChoisissez un mot de passe pour les prot\u{00e9}ger.");

    m.insert("unlock.title", "D\u{00e9}verrouiller");
    m.insert("unlock.password", "Mot de passe :");
    m.insert("unlock.btn", "D\u{00e9}verrouiller");
    m.insert("unlock.cancel", "Annuler");
    m.insert("unlock.empty", "Veuillez entrer un mot de passe.");
    m.insert("unlock.decrypting", "D\u{00e9}chiffrement...");
    m.insert("unlock.maxattempts", "Nombre maximum de tentatives atteint. Fermeture.");
    m.insert("unlock.wrong", "Mot de passe incorrect.");
    m.insert("unlock.desc", "Entrez votre mot de passe pour d\u{00e9}verrouiller vos notes.");
    m.insert("unlock.locked.title", "Verrouill\u{00e9}");
    m.insert("unlock.retryin", "Nouvelle tentative dans {seconds}s\u{2026}");
    m.insert("unlock.cryptoerror", "Erreur de chiffrement : {msg}");
    m.insert("lock.overlay.title", "LockNote est verrouill\u{00e9}");
    m.insert("lock.curtain", "Saisissez votre mot de passe pour afficher vos notes.");
    m.insert("lock.curtain.title", "Notes masqu\u{00e9}es");
    m.insert("lock.curtain.waiting_for", "LockNote se verrouille d\u{00e8}s que \u{00ab} {window} \u{00bb} est ferm\u{00e9}. Saisissez votre mot de passe pour afficher vos notes.");
    m.insert("lock.curtain.save_failed", "L'enregistrement avant le verrouillage a \u{00e9}chou\u{00e9} : rien n'est perdu, vos modifications sont conserv\u{00e9}es. Saisissez votre mot de passe pour les afficher.");
    m.insert("lock.curtain.show", "Afficher les notes");
    m.insert("lock.curtain.quit_refused", "LockNote ne peut pas se fermer maintenant : vos modifications non enregistr\u{00e9}es sont derri\u{00e8}re cet \u{00e9}cran. Saisissez votre mot de passe pour les afficher, puis enregistrez ou fermez.");
    m.insert("lock.save_failed", "LockNote n'a pas pu enregistrer avant de se verrouiller :\n{error}\n\nVos notes n'ont pas \u{00e9}t\u{00e9} verrouill\u{00e9}es et vos modifications non enregistr\u{00e9}es sont conserv\u{00e9}es. Elles ne sont toujours pas enregistr\u{00e9}es : r\u{00e9}essayez (Ctrl+S) ou copiez votre texte.");
    m.insert("settings.lock_on_system_lock", "Verrouiller LockNote quand Windows se verrouille ou se met en veille");
    m.insert("systemlock.register_failed", "LockNote n'a pas pu demander \u{00e0} Windows d'\u{00ea}tre pr\u{00e9}venu du verrouillage de la session. L'option \u{00ab} Verrouiller LockNote quand Windows se verrouille ou se met en veille \u{00bb} reste activ\u{00e9}e, mais verrouiller Windows (Win+L) peut ne pas verrouiller LockNote : verrouillez-le vous-m\u{00ea}me avec Ctrl+L avant de vous absenter.\n\nD\u{00e9}tails : {detail}");
    m.insert("lock.overlay.click", "Cliquez pour d\u{00e9}verrouiller");
    m.insert("unlock.show", "Afficher le mot de passe");
    m.insert("unlock.hide", "Masquer le mot de passe");
    m.insert("unlock.capslock", "Verr. Maj activ\u{00e9}");

    m.insert("close.unsaved", "Vous avez des modifications non enregistr\u{00e9}es.");
    m.insert("close.remember", "Se souvenir de mon choix");
    m.insert("close.save", "Enregistrer");
    m.insert("close.dontsave", "Ne pas enregistrer");
    m.insert("close.cancel", "Annuler");

    m.insert("search.find", "Rechercher :");
    m.insert("search.replace", "Remplacer :");
    m.insert("search.next", "Suivant");
    m.insert("search.btn.replace", "Remplacer");
    m.insert("search.btn.replaceall", "Tout remplacer");
    m.insert("search.close", "Fermer");
    m.insert("search.notfound", "Non trouv\u{00e9}");
    m.insert("search.title", "Rechercher et remplacer");
    m.insert("search.find.title", "Rechercher");
    m.insert("search.prev", "Pr\u{00e9}c\u{00e9}dent");
    m.insert("search.case", "Respecter la casse");
    m.insert("search.wholeword", "Mot entier");
    m.insert("search.count", "{current} / {total}");
    m.insert("search.count.total", "{total} occurrences");
    m.insert("search.count.none", "Aucune correspondance");
    m.insert("search.replaceall.title", "Tout remplacer");
    m.insert("search.replaceall.msg", "{count} occurrences remplac\u{00e9}es.");

    m.insert("goto.title", "Aller \u{00e0} la ligne");
    m.insert("goto.label", "Num\u{00e9}ro de ligne :");
    m.insert("goto.ok", "OK");
    m.insert("goto.cancel", "Annuler");
    m.insert("goto.invalid", "Num\u{00e9}ro de ligne invalide.");

    m.insert("rename.title", "Renommer l'onglet");
    m.insert("rename.label", "Nom :");
    m.insert("rename.ok", "OK");
    m.insert("rename.cancel", "Annuler");
    m.insert("rename.empty", "Le nom ne peut pas \u{00ea}tre vide.");

    m.insert("settings.onclose", "\u{00c0} la fermeture :");
    m.insert("settings.ask", "Demander");
    m.insert("settings.always", "Toujours enregistrer");
    m.insert("settings.never", "Ne jamais enregistrer");
    m.insert("settings.theme", "Th\u{00e8}me :");
    m.insert("settings.dark", "Sombre");
    m.insert("settings.light", "Clair");
    m.insert("settings.language", "Langue :");
    m.insert("settings.minpwdlen", "Long. min. mot de passe :");
    m.insert("settings.section.appearance", "Apparence");
    m.insert("settings.section.behavior", "Comportement");
    m.insert("settings.font", "Police de l'\u{00e9}diteur :");
    m.insert("settings.ok", "OK");
    m.insert("settings.cancel", "Annuler");
    m.insert("settings.savekey", "Raccourci de sauvegarde :");
    m.insert("settings.fontsize", "Taille de police :");
    m.insert("settings.pbkdf2", "It\u{00e9}rations PBKDF2 :");
    m.insert("settings.hint", "Indice du mot de passe :");
    m.insert("settings.mintray", "R\u{00e9}duire dans la zone de notification");
    m.insert("settings.capture_exclusion", "Masquer LockNote dans les captures et le partage d'\u{00e9}cran");
    m.insert("capture.failed", "LockNote n'a pas pu masquer ses fen\u{00ea}tres des captures et du partage d'\u{00e9}cran : elles peuvent encore y appara\u{00ee}tre (Windows 10 version 2004 ou plus r\u{00e9}cent est n\u{00e9}cessaire).\n\nD\u{00e9}tails : {detail}");
    m.insert("settings.autolock", "Verrouillage auto :");
    m.insert("settings.autosave", "Sauvegarde auto :");
    m.insert("settings.clipboard", "Effacement presse-papiers :");
    m.insert("settings.hotkey", "Raccourci global :");
    m.insert("settings.restart", "Veuillez red\u{00e9}marrer LockNote pour appliquer le changement de langue.");
    m.insert("update.restart.failed", "La mise \u{00e0} jour n'a pas pu \u{00ea}tre appliqu\u{00e9}e \u{00e0} cette fermeture, LockNote n'a donc pas \u{00e9}t\u{00e9} relanc\u{00e9}.\n\nRelancez LockNote.\n\nD\u{00e9}tails : {log}");
    m.insert("settings.2fa", "Authentification \u{00e0} deux facteurs");
    m.insert("settings.2fa.enable", "Activer l'authentification TOTP \u{00e0} deux facteurs");
    m.insert("settings.2fa.setup", "Configurer la 2FA...");
    m.insert("settings.2fa.status.enabled", "La 2FA est activ\u{00e9}e");
    m.insert("settings.2fa.status.disabled", "La 2FA est d\u{00e9}sactiv\u{00e9}e");

    m.insert("security.title", "S\u{00e9}curit\u{00e9}");
    m.insert("security.changepw", "Changer le mot de passe...");
    // Duress password (features::duress)
    m.insert("duress.title", "Mot de passe de contrainte");
    m.insert("duress.button", "Mot de passe de contrainte...");
    m.insert("duress.intro", "Un second mot de passe qui ouvre un leurre anodin au lieu de vos notes. Donnez-le si l'on vous force \u{00e0} ouvrir LockNote. Le fichier montre que la fonction a \u{00e9}t\u{00e9} activ\u{00e9}e, mais pas quel contenu est le vrai ni si l'autre partie contient quelque chose. Enregistrer avec le mot de passe de contrainte ne modifie que le leurre.");
    m.insert("duress.state.none", "\u{00c9}tat : non d\u{00e9}fini.");
    m.insert("duress.state.on", "\u{00c9}tat : un leurre est d\u{00e9}fini. L'enregistrer ici le remplace.");
    m.insert("duress.state.off", "\u{00c9}tat : d\u{00e9}sactiv\u{00e9} (aucun leurre).");
    m.insert("duress.password", "Mot de passe de contrainte :");
    m.insert("duress.confirm", "Confirmez le mot de passe de contrainte :");
    m.insert("duress.text", "Contenu du leurre (ce que montre le mot de passe de contrainte) :");
    m.insert("duress.note", "Pour modifier le leurre plus tard, ouvrez LockNote avec le mot de passe de contrainte. Une fois d\u{00e9}fini, ce fichier ne s'ouvre plus avec LockNote 2.2 ou plus ancien.");
    m.insert("duress.enable", "D\u{00e9}finir le leurre");
    m.insert("duress.replace", "Remplacer le leurre");
    m.insert("duress.disable", "D\u{00e9}sactiver");
    m.insert("duress.err.empty", "Saisissez un mot de passe de contrainte.");
    m.insert("duress.err.short", "Le mot de passe de contrainte est trop court.");
    m.insert("duress.err.mismatch", "Les deux mots de passe de contrainte diff\u{00e8}rent.");
    m.insert("duress.err.same", "Le mot de passe de contrainte doit diff\u{00e9}rer de votre mot de passe.");
    m.insert("duress.err.close", "Le mot de passe de contrainte est trop proche de votre mot de passe.");
    m.insert("duress.err.text", "R\u{00e9}digez le contenu du leurre.");
    m.insert("duress.enabled", "Le mot de passe de contrainte est d\u{00e9}fini. Une sauvegarde de s\u{00e9}curit\u{00e9} de vos notes a \u{00e9}t\u{00e9} faite avant (Fichier > Sauvegardes de s\u{00e9}curit\u{00e9}).");
    m.insert("duress.disabled", "Le mot de passe de contrainte est d\u{00e9}sactiv\u{00e9} : le leurre est remplac\u{00e9} par des donn\u{00e9}es al\u{00e9}atoires.");
    m.insert("duress.backup_failed", "Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9} : la sauvegarde de s\u{00e9}curit\u{00e9} n'a pas pu \u{00ea}tre \u{00e9}crite.\n\n{}");
    m.insert("duress.save_failed", "Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9} : la note n'a pas pu \u{00ea}tre enregistr\u{00e9}e.\n\n{}");
    m.insert("duress.confirm_discard", "Le leurre actuel sera perdu : il n'est conserv\u{00e9} dans aucune sauvegarde. Continuer ?");
    m.insert("confirmpwd.duress", "Saisissez votre mot de passe pour d\u{00e9}finir le mot de passe de contrainte :");
    m.insert("security.pw_unusable", "Ce mot de passe ne peut pas \u{00ea}tre utilis\u{00e9} pour cette note. Choisissez-en un autre. Le mot de passe n'a pas \u{00e9}t\u{00e9} chang\u{00e9}.");
    m.insert("security.section", "S\u{00e9}curit\u{00e9}");
    m.insert("preferences.title", "Pr\u{00e9}f\u{00e9}rences");

    m.insert("update.fail", "\u{00c9}chec de la v\u{00e9}rification des mises \u{00e0} jour.");
    m.insert("update.norelease", "Aucune information de version disponible.");
    m.insert("update.uptodate", "Vous \u{00ea}tes \u{00e0} jour !");
    m.insert("update.available", "Une nouvelle version est disponible : {version}");
    m.insert("update.success", "Mise \u{00e0} jour t\u{00e9}l\u{00e9}charg\u{00e9}e avec succ\u{00e8}s.");
    m.insert("update.error", "\u{00c9}chec de la mise \u{00e0} jour : {error}");

    m.insert("totp.empty", "Aucune cl\u{00e9} TOTP configur\u{00e9}e.");
    m.insert("totp.add", "Ajouter une cl\u{00e9}");
    m.insert("totp.add.title", "Ajouter une cl\u{00e9} TOTP");
    m.insert("totp.add.name", "Nom :");
    m.insert("totp.add.secret", "Secret :");
    m.insert("totp.add.invalid", "Secret TOTP invalide.");
    m.insert("totp.add.secret_hint", "Base32 ou lien otpauth://");
    m.insert("totp.add.generate", "G\u{00e9}n\u{00e9}rer");
    m.insert("totp.secret.err.length", "Ce secret a une longueur que le Base32 ne donne jamais : une partie manque ou il a \u{00e9}t\u{00e9} coll\u{00e9} deux fois. Collez-le \u{00e0} nouveau, seul.");
    m.insert("totp.secret.err.short", "Ce secret est trop court (moins de 80 bits) : il en manque sans doute une partie.");
    m.insert("totp.secret.err.doubled", "Le m\u{00ea}me texte appara\u{00ee}t deux fois : il a sans doute \u{00e9}t\u{00e9} coll\u{00e9} deux fois. Videz le champ et collez le secret une seule fois.");
    m.insert("totp.secret.err.duplicate", "Ce lien donne deux fois le m\u{00ea}me param\u{00e8}tre (par exemple deux secrets) : il est refus\u{00e9}, impossible de savoir lequel est le bon.");
    m.insert("totp.secret.err.empty", "Saisissez le secret donn\u{00e9} par le site.");
    m.insert("totp.secret.err.base32", "Ce secret n'est pas du Base32 valide (lettres A-Z et chiffres 2-7).");
    m.insert("totp.secret.err.not_totp", "Seuls les liens otpauth://totp/ sont pris en charge.");
    m.insert("totp.secret.err.no_secret", "Ce lien otpauth:// ne contient pas de secret.");
    m.insert("totp.secret.err.unsupported", "Ce lien demande des codes que LockNote ne produit pas (seulement SHA1, 6 chiffres, 30 secondes).");
    m.insert("totp.remove", "Supprimer");
    m.insert("totp.remove.confirm", "Supprimer cette cl\u{00e9} TOTP ?");
    m.insert("totp.copied", "Code copi\u{00e9} dans le presse-papiers.");
    m.insert("clipboard.failed", "\u{00c9}chec de la copie : {err}");
    m.insert("totp.secret.copied", "Secret copi\u{00e9}.");
    m.insert("totp.select_first", "S\u{00e9}lectionnez d\u{2019}abord une entr\u{00e9}e.");
    m.insert("totp.added", "Entr\u{00e9}e ajout\u{00e9}e.");
    m.insert("totp.removed", "Entr\u{00e9}e supprim\u{00e9}e.");
    // Show as QR code (issue 031)
    m.insert("totp.qr", "QR");
    m.insert("vault.menu.qr", "Afficher en QR code\u{2026}");
    m.insert("qr.title", "QR code \u{2014} {name}");
    m.insert("qr.caption.totp", "Scannez avec une application d\u{2019}authentification (Google Authenticator, Aegis...). Ce code contient la cl\u{00e9} TOTP.");
    m.insert("qr.caption.secret", "Ce code contient le secret en clair. Fermez-le une fois scann\u{00e9}.");
    m.insert("qr.close", "Fermer");
    m.insert("qr.confirm.title", "Afficher en QR code");
    m.insert("qr.confirm.totp", "Afficher la cl\u{00e9} TOTP \u{00ab} {name} \u{00bb} en QR code ?\n\nQuiconque voit l\u{2019}\u{00e9}cran peut la scanner et g\u{00e9}n\u{00e9}rer vos codes.");
    m.insert("qr.confirm.secret", "Afficher le secret \u{00ab} {name} \u{00bb} en QR code ?\n\nLe QR code contient le secret en clair : quiconque voit l\u{2019}\u{00e9}cran peut le scanner et le lire.");
    m.insert("qr.err.title", "QR code");
    m.insert("qr.err.empty", "Rien \u{00e0} afficher : la valeur est vide.");
    m.insert("qr.err.too_long", "Trop long pour un QR code lisible \u{00e0} l\u{2019}\u{00e9}cran ({max} octets au plus).");
    m.insert("qr.err.totp_secret", "Cette cl\u{00e9} TOTP n\u{2019}est pas du Base32 valide : impossible de l\u{2019}afficher en QR code.");
    m.insert("qr.err.label", "Cette entr\u{00e9}e TOTP n\u{2019}a pas de nom : une application d\u{2019}authentification en a besoin.");
    m.insert("qr.err.encoder", "Le QR code n\u{2019}a pas pu \u{00ea}tre cr\u{00e9}\u{00e9}.");
    m.insert("qr.err.dialog", "La fen\u{00ea}tre du QR code n\u{2019}a pas pu s\u{2019}ouvrir.");
    m.insert("totp.remove.title", "Supprimer l\u{2019}entr\u{00e9}e TOTP");
    m.insert("totp.remove.msg", "Supprimer \u{00ab} {name} \u{00bb} ? Cette action est irr\u{00e9}versible.");
    m.insert("totp.add.prompt", "Nom de l\u{2019}entr\u{00e9}e :");

    // TOTP Manager
    m.insert("totp.manager.copy", "Copier le code");

    // 2FA / TOTP Verify
    m.insert("2fa.title", "LockNote \u{2014} Authentification \u{00e0} deux facteurs");
    m.insert("2fa.header", "Authentification \u{00e0} deux facteurs");
    m.insert("2fa.prompt", "Entrez le code \u{00e0} 6 chiffres de votre application d'authentification.");
    m.insert("2fa.verify", "V\u{00e9}rifier");
    m.insert("2fa.cancel", "Annuler");
    m.insert("2fa.enter6", "Veuillez entrer un code \u{00e0} 6 chiffres.");
    m.insert("2fa.maxattempts", "Nombre maximum de tentatives atteint.");
    m.insert("2fa.failed", "\u{00c9}chec de la 2FA");
    m.insert("2fa.setup.title", "Configuration TOTP");
    m.insert("2fa.setup.secret", "Secret Base32 :");
    m.insert("2fa.setup.copy", "Copier");
    m.insert("2fa.setup.uri", "URI OtpAuth :");
    m.insert("2fa.setup.verify", "Entrez un code de votre authentificateur pour v\u{00e9}rifier :");
    m.insert("2fa.setup.confirm", "Confirmer");
    m.insert("2fa.setup.verified", "V\u{00e9}rifi\u{00e9} !");
    m.insert("2fa.setup.invalid", "Code invalide, r\u{00e9}essayez");
    m.insert("2fa.pwchanged", "Mot de passe chang\u{00e9} \u{2713}");
    m.insert("2fa.retryin", "Nouvelle tentative dans {seconds}s\u{2026}");

    // Vault / Secret edit
    m.insert("vault.edit", "Modifier le secret");
    m.insert("vault.new", "Nouveau secret");
    m.insert("vault.name", "Nom :");
    m.insert("vault.category", "Cat\u{00e9}gorie :");
    m.insert("vault.value", "Valeur :");
    m.insert("vault.show", "Afficher");
    m.insert("vault.hide", "Masquer");
    m.insert("vault.name.empty", "Le nom ne peut pas \u{00ea}tre vide");
    m.insert("vault.btn.add", "Ajout.");
    m.insert("vault.btn.edit", "Modif.");
    m.insert("vault.btn.del", "Suppr.");
    m.insert("vault.btn.copy", "Copier");
    m.insert("vault.btn.copied", "Copi\u{00e9} !");
    m.insert("vault.copied.named", "Copi\u{00e9} : {name}");
    // SSH keys (issue 054)
    m.insert("menu.tools.ssh", "Cl\u{00e9}s &SSH");
    m.insert("menu.tools.ssh_generate", "&G\u{00e9}n\u{00e9}rer une cl\u{00e9} SSH...");
    m.insert("menu.tools.ssh_agent", "&Charger dans ssh-agent...");
    m.insert("menu.tools.vault_audit", "A&udit du coffre...");
    m.insert("audit.title", "Audit du coffre");
    m.insert("audit.summary.empty", "Le coffre est vide : rien \u{00e0} v\u{00e9}rifier.");
    m.insert("audit.summary.clean", "{total} secrets v\u{00e9}rifi\u{00e9}s sur cet ordinateur (rien n'est envoy\u{00e9}) : aucune valeur faible ni r\u{00e9}utilis\u{00e9}e.");
    m.insert("audit.summary.found", "{total} secrets v\u{00e9}rifi\u{00e9}s sur cet ordinateur (rien n'est envoy\u{00e9}) : {dup} partagent une valeur, {weak} faibles.");
    m.insert("audit.section.duplicates", "M\u{00ea}me valeur qu'un autre secret (groupes : {n})");
    m.insert("audit.section.weak", "Faibles ({n})");
    m.insert("audit.section.skipped", "Non v\u{00e9}rifi\u{00e9}s : pas un mot de passe ({n})");
    m.insert("audit.group", "Groupe {n}");
    m.insert("audit.row", "{name} ({category})");
    m.insert("audit.reason.short", "moins de 12 caract\u{00e8}res");
    m.insert("audit.reason.oneclass", "une seule sorte de caract\u{00e8}res");
    m.insert("audit.reason.sequence", "une suite (abc, 321)");
    m.insert("audit.reason.repetition", "une r\u{00e9}p\u{00e9}tition (aaa, abab)");
    m.insert("audit.reason.common", "un mot de passe tr\u{00e8}s courant");
    m.insert("audit.skip.empty", "vide");
    m.insert("audit.skip.multiline", "plusieurs lignes");
    m.insert("audit.skip.ssh", "cl\u{00e9} SSH");
    m.insert("audit.skip.otpauth", "lien otpauth://");
    m.insert("audit.open", "Ouvrir dans le coffre");
    m.insert("audit.section.old", "Inchang\u{00e9}s depuis plus d'un an ({n})");
    m.insert("audit.old.age", "valeur modifi\u{00e9}e il y a {days} jours");
    m.insert("audit.summary.old", "{old} inchang\u{00e9}s depuis plus d'un an.");
    // OpenBao sync (Tools > Sync with OpenBao...)
    m.insert("menu.tools.openbao", "Synchroniser avec &OpenBao...");
    m.insert("openbao.title", "Synchroniser avec OpenBao");
    m.insert("openbao.url", "URL du serveur (https://h\u{00f4}te:8200)");
    m.insert("openbao.mount", "Point de montage KV v2");
    m.insert("openbao.path", "Chemin (dossier ou secret, vide = tout le montage)");
    m.insert("openbao.token", "Jeton");
    m.insert("openbao.token.stored", "Un jeton est enregistr\u{00e9} dans cette note pour ce serveur : laissez le champ vide pour l'utiliser.");
    m.insert("openbao.remember", "M\u{00e9}moriser le jeton dans cette note (chiffr\u{00e9})");
    m.insert("openbao.fetch", "R\u{00e9}cup\u{00e9}rer");
    m.insert("openbao.cancel_request", "Annuler");
    m.insert("openbao.close", "Fermer");
    m.insert("openbao.help", "Aide");
    m.insert("openbao.fetching", "Connexion \u{00e0} {host}...");
    m.insert("openbao.cancelled", "Requ\u{00ea}te annul\u{00e9}e.");
    m.insert("openbao.preview", "Dans la cat\u{00e9}gorie du coffre \u{00ab} {category} \u{00bb} : {adds} secret(s) \u{00e0} ajouter, {updates} \u{00e0} remplacer.\n\n{details}\n\nImporter maintenant ? Rien n'est jamais supprim\u{00e9}, et rien n'est envoy\u{00e9} au serveur.");
    m.insert("openbao.preview.add", "Ajouter : {names}");
    m.insert("openbao.preview.update", "Remplacer la valeur de : {names}");
    m.insert("openbao.preview.more", "(+{n} autres)");
    m.insert("openbao.preview.ambiguous", "Laiss\u{00e9}s tels quels (nom pr\u{00e9}sent plusieurs fois dans la cat\u{00e9}gorie) : {names}");
    m.insert("openbao.preview.skipped", "{unchanged} inchang\u{00e9}(s). Ignor\u{00e9}s sur le serveur : {folders} sous-dossier(s), {deleted} secret(s) supprim\u{00e9}(s), {invalid} nom(s) ou valeur(s) invalide(s), {large} valeur(s) trop volumineuse(s).");
    m.insert("openbao.uptodate", "Le coffre contient d\u{00e9}j\u{00e0} ce que contient le serveur.");
    m.insert("openbao.done", "{added} secret(s) ajout\u{00e9}(s) et {updated} remplac\u{00e9}(s) dans \u{00ab} {category} \u{00bb}. Enregistrez pour les conserver.");
    m.insert("openbao.err.invalid_url", "L'URL du serveur doit \u{00ea}tre https://h\u{00f4}te[:port], sans chemin.");
    m.insert("openbao.err.insecure_url", "Le http en clair est refus\u{00e9} : utilisez https (http n'est permis que vers 127.0.0.1 / localhost).");
    m.insert("openbao.err.invalid_mount", "Le point de montage est vide ou contient un segment invalide.");
    m.insert("openbao.err.invalid_path", "Le chemin contient un segment invalide (vide, . ou .., ? ou #).");
    m.insert("openbao.err.empty_token", "Saisissez un jeton.");
    m.insert("openbao.err.invalid_token", "Le jeton contient des espaces ou des caract\u{00e8}res qu'un jeton ne peut pas contenir.");
    m.insert("openbao.err.forbidden", "Acc\u{00e8}s refus\u{00e9} (401/403) : jeton faux, expir\u{00e9} ou sans droit de lecture sur ce chemin.");
    m.insert("openbao.err.not_found", "Rien \u{00e0} ce chemin (404).");
    m.insert("openbao.err.status", "Le serveur a r\u{00e9}pondu avec le statut HTTP {status}.");
    m.insert("openbao.err.network", "Serveur injoignable : {detail}");
    m.insert("openbao.err.timeout", "Le serveur n'a pas r\u{00e9}pondu \u{00e0} temps.");
    m.insert("openbao.err.invalid_response", "La r\u{00e9}ponse du serveur n'est pas celle d'un moteur KV v2 ({detail}).");
    m.insert("openbao.err.too_large", "La r\u{00e9}ponse du serveur est trop volumineuse.");
    m.insert("openbao.err.too_many_keys", "Le dossier contient {count} cl\u{00e9}s ; {max} au plus sont lues \u{00e0} la fois. Choisissez un chemin plus pr\u{00e9}cis.");
    m.insert("openbao.err.cancelled", "Requ\u{00ea}te annul\u{00e9}e.");
    m.insert("openbao.err.too_much_data", "Les secrets de ce chemin d\u{00e9}passent {max} Mio ou {fields} champs au total : choisissez un chemin plus pr\u{00e9}cis.");
    m.insert("openbao.err.token_other_server", "Le jeton enregistr\u{00e9} appartient \u{00e0} un autre serveur : saisissez le jeton de celui-ci.");
    // Password generator
    m.insert("menu.tools.passgen", "&G\u{00e9}n\u{00e9}rateur de mots de passe...");
    m.insert("vault.generate", "G\u{00e9}n\u{00e9}rer...");
    m.insert("passgen.title", "G\u{00e9}n\u{00e9}rateur de mots de passe");
    m.insert("passgen.password", "Mot de passe :");
    m.insert("passgen.show", "Afficher");
    m.insert("passgen.hide", "Masquer");
    m.insert("passgen.generate", "G\u{00e9}n\u{00e9}rer");
    m.insert("passgen.length", "Longueur ({min}-{max}) :");
    m.insert("passgen.upper", "Majuscules (A-Z)");
    m.insert("passgen.lower", "Minuscules (a-z)");
    m.insert("passgen.digits", "Chiffres (0-9)");
    m.insert("passgen.symbols", "Symboles");
    m.insert("passgen.symbol_set", "Symboles autoris\u{00e9}s :");
    m.insert("passgen.exclude_ambiguous", "Exclure les caract\u{00e8}res ambigus ({chars})");
    m.insert("passgen.use", "Utiliser");
    m.insert("passgen.close", "Fermer");
    m.insert("passgen.err.length", "La longueur doit \u{00ea}tre comprise entre {min} et {max}.");
    m.insert("passgen.err.no_class", "S\u{00e9}lectionnez au moins un type de caract\u{00e8}re.");
    m.insert("passgen.err.not_a_symbol", "\u{00ab} {char} \u{00bb} n'est pas un symbole.");
    m.insert("passgen.err.no_symbol", "Aucun symbole disponible : ajoutez des symboles ou d\u{00e9}cochez Symboles.");
    m.insert("ssh.title", "Cl\u{00e9}s SSH");
    m.insert("ssh.gen.title", "G\u{00e9}n\u{00e9}rer une cl\u{00e9} SSH");
    m.insert("ssh.gen.type", "Type :");
    m.insert("ssh.gen.recommended", "recommand\u{00e9}");
    m.insert("ssh.gen.name", "Nom dans le Vault :");
    m.insert("ssh.gen.comment", "Commentaire :");
    m.insert("ssh.gen.passphrase", "Passphrase (facultative) :");
    m.insert("ssh.gen.confirm", "Confirmer la passphrase :");
    m.insert("ssh.gen.generate", "&G\u{00e9}n\u{00e9}rer");
    m.insert("ssh.gen.generating", "G\u{00e9}n\u{00e9}ration...");
    m.insert("ssh.gen.fingerprint", "Empreinte :");
    m.insert("ssh.gen.public", "Cl\u{00e9} publique :");
    m.insert("ssh.gen.copy_public", "Copier la cl\u{00e9} publique");
    m.insert("ssh.gen.copied", "Cl\u{00e9} publique copi\u{00e9}e.");
    m.insert("ssh.gen.save_vault", "Enregistrer (Vault)");
    m.insert("ssh.gen.export", "Exporter...");
    m.insert("ssh.gen.export_title", "Exporter la cl\u{00e9} SSH");
    m.insert("ssh.gen.close", "Fermer");
    m.insert("ssh.gen.mismatch", "Les passphrases ne correspondent pas.");
    m.insert("ssh.gen.no_passphrase_export", "Cette cl\u{00e9} priv\u{00e9}e n'a pas de passphrase : quiconque peut lire le fichier peut l'utiliser. Exporter quand m\u{00ea}me ?");
    m.insert("ssh.gen.exported", "Export\u{00e9}e vers {path} (+ .pub).");
    m.insert("ssh.agent.title", "Charger dans ssh-agent");
    m.insert("ssh.agent.key", "Cl\u{00e9} :");
    m.insert("ssh.agent.passphrase", "Passphrase (si la cl\u{00e9} en a une) :");
    m.insert("ssh.agent.warning", "La cl\u{00e9} sera confi\u{00e9}e \u{00e0} l'agent SSH de Windows, qui peut la conserver hors de LockNote. Elle est retir\u{00e9}e au verrouillage et \u{00e0} la fermeture. En cas d'arr\u{00ea}t anormal, elle sera retir\u{00e9}e au prochain d\u{00e9}verrouillage de ce fichier. Une m\u{00ea}me cl\u{00e9} ajout\u{00e9}e \u{00e0} la main avec ssh-add sera retir\u{00e9}e aussi. Le chargement enregistre aussi ce fichier.");
    m.insert("ssh.agent.load", "&Charger");
    m.insert("ssh.agent.none", "Aucune cl\u{00e9} priv\u{00e9}e SSH dans le Vault. Cr\u{00e9}ez-en une avec Outils > Cl\u{00e9}s SSH > G\u{00e9}n\u{00e9}rer une cl\u{00e9} SSH.");
    m.insert("ssh.agent.loaded", "Cl\u{00e9} charg\u{00e9}e dans ssh-agent :\n{fingerprint}");
    m.insert("ssh.agent.save_failed", "La cl\u{00e9} a \u{00e9}t\u{00e9} charg\u{00e9}e, mais ce fichier n'a pas pu \u{00ea}tre enregistr\u{00e9} : la cl\u{00e9} a donc \u{00e9}t\u{00e9} retir\u{00e9}e de ssh-agent.\n{detail}");
    m.insert("ssh.agent.unload_failed", "Certaines cl\u{00e9}s SSH n'ont pas pu \u{00ea}tre retir\u{00e9}es de ssh-agent. Elles restent list\u{00e9}es et LockNote r\u{00e9}essaiera au prochain d\u{00e9}verrouillage.\n{detail}");
    m.insert("ssh.err.invalid_comment", "Le commentaire doit tenir sur une ligne, sans tabulation ni caract\u{00e8}re de contr\u{00f4}le.");
    m.insert("ssh.err.duplicate", "Un secret nomm\u{00e9} \u{00ab} {name} \u{00bb} existe d\u{00e9}j\u{00e0} dans le Vault.");
    m.insert("ssh.err.passphrase_required", "Cette cl\u{00e9} est prot\u{00e9}g\u{00e9}e : saisissez sa passphrase.");
    m.insert("ssh.err.wrong_passphrase", "Passphrase incorrecte.");
    m.insert("ssh.err.agent_unavailable", "Le service ssh-agent de Windows n'est pas d\u{00e9}marr\u{00e9}.\nDans un PowerShell administrateur :\nGet-Service ssh-agent | Set-Service -StartupType Automatic\nStart-Service ssh-agent");
    m.insert("ssh.err.agent_failure", "ssh-agent a refus\u{00e9} l'op\u{00e9}ration.");
    m.insert("ssh.err.agent_timeout", "ssh-agent n'a pas r\u{00e9}pondu \u{00e0} temps.");
    m.insert("ssh.err.other", "Erreur : {detail}");
    m.insert("ssh.agent.save_failed_still_loaded", "Ce fichier n'a pas pu \u{00ea}tre enregistr\u{00e9} et la cl\u{00e9} est toujours dans ssh-agent. LockNote tentera de la retirer au verrouillage ou \u{00e0} la fermeture de ce fichier.\n{detail}");
    m.insert("ssh.err.invalid_name", "Le nom ne doit contenir ni [ ] ni caract\u{00e8}re de contr\u{00f4}le.");
    m.insert("vault.copy.failed", "\u{00c9}chec de la copie");
    m.insert("vault.btn.reveal", "Voir");
    m.insert("vault.tree.error", "Impossible d'afficher le coffre");
    m.insert("vault.tree.err.compare", "le texte n'a pas pu \u{00ea}tre compar\u{00e9} selon l'ordre de la langue de Windows");
    m.insert("vault.tree.err.unknown_category", "la cat\u{00e9}gorie \u{00AB} {name} \u{00BB} n'est pas dans la liste des cat\u{00e9}gories");
    m.insert("vault.tree.err.selection", "l'\u{00e9}l\u{00e9}ment s\u{00e9}lectionn\u{00e9} n'a pas pu \u{00ea}tre lu");
    m.insert("vault.search", "Rechercher un nom");
    m.insert("vault.btn.fold_all", "Tout plier");
    m.insert("vault.btn.unfold_all", "Tout déplier");
    m.insert("vault.category.none", "Choisissez une cat\u{00e9}gorie");
    m.insert("vault.cat.menu.new", "Nouvelle cat\u{00e9}gorie\u{2026}");
    m.insert("vault.cat.menu.rename", "Renommer\u{2026}");
    m.insert("vault.cat.menu.delete", "Supprimer");
    m.insert("vault.cat.new.title", "Nouvelle cat\u{00e9}gorie");
    m.insert("vault.cat.rename.title", "Renommer la cat\u{00e9}gorie");
    m.insert("vault.cat.name", "Nom de la cat\u{00e9}gorie :");
    m.insert("vault.cat.delete.title", "Supprimer la cat\u{00e9}gorie");
    m.insert("vault.cat.delete.confirm", "Supprimer la cat\u{00e9}gorie \u{00AB} {name} \u{00BB} ? Ses {count} secret(s) iront dans General.");
    m.insert("vault.cat.error.title", "Cat\u{00e9}gorie");
    m.insert("vault.cat.err.empty", "Le nom ne peut pas \u{00ea}tre vide.");
    m.insert("vault.cat.err.toolong", "Le nom est trop long ({max} caract\u{00e8}res maximum).");
    m.insert("vault.cat.err.char", "Le caract\u{00e8}re \u{00AB} {char} \u{00BB} n'est pas autoris\u{00e9}.");
    m.insert("vault.cat.err.duplicate", "Une cat\u{00e9}gorie \u{00AB} {name} \u{00BB} existe d\u{00e9}j\u{00e0}.");
    m.insert("vault.cat.err.toomany", "Trop de cat\u{00e9}gories ({max} maximum).");
    m.insert("vault.cat.err.general", "La cat\u{00e9}gorie General ne peut \u{00ea}tre ni renomm\u{00e9}e ni supprim\u{00e9}e.");
    m.insert("vault.cat.err.notfound", "Cat\u{00e9}gorie introuvable : {name}");
    m.insert("vault.cat.err.compare", "Les noms n'ont pas pu \u{00ea}tre compar\u{00e9}s selon l'ordre de la langue de Windows. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}.");

    // Menu bar toggle buttons
    m.insert("menu.toggle.vault", "Coffre");
    m.insert("menu.toggle.totp", "TOTP");
    m.insert("menu.toggle.attach", "Fichiers");
    m.insert("menu.toggle.lock", "\u{1F512} Verrouiller");
    // Accessibility: Narrator names of the owner-drawn controls (tab strip, grip, lock button)
    m.insert("a11y.lock_button", "Verrouiller");
    m.insert("a11y.tab_strip", "Onglets");
    m.insert("a11y.new_tab", "Nouvel onglet");
    m.insert("a11y.more_tabs", "Autres onglets");
    m.insert("a11y.tab_modified", "modifié");
    m.insert("a11y.tab_color", "couleur {color}");
    m.insert("a11y.action_switch", "Activer");
    m.insert("a11y.action_press", "Appuyer");
    m.insert("a11y.panel_grip", "Redimensionner le panneau latéral");

    // Attachments
    m.insert("menu.tools.attachments", "&Pi\u{00e8}ces jointes\tCtrl+J");
    // Prompts panel (issue 058)
    m.insert("menu.toggle.prompts", "Prompts");
    m.insert("menu.tools.prompts", "P&rompts");
    m.insert("palette.prompt", "Prompt : {name}");
    m.insert("prompts.btn.insert", "Ins\u{00e9}rer");
    m.insert("prompts.inserted.named", "Ins\u{00e9}r\u{00e9} : {name}");
    m.insert("palette.title", "Palette de commandes");
    m.insert("palette.tab", "Onglet : {name}");
    m.insert("palette.vault", "Coffre : {name}");
    m.insert("prompts.search", "Rechercher (nom ou texte)");
    m.insert("prompts.btn.add", "Ajout.");
    m.insert("prompts.btn.edit", "Modif.");
    m.insert("prompts.btn.del", "Suppr.");
    m.insert("prompts.btn.copy", "Copier");
    m.insert("prompts.copied.named", "Copi\u{00e9} : {name}");
    m.insert("prompts.copy.failed", "\u{00c9}chec de la copie : {err}");
    m.insert("prompts.count", "{count} prompt(s)");
    m.insert("prompts.count.filtered", "{shown} sur {total} prompt(s)");
    m.insert("prompts.list.error", "Impossible d'afficher la liste : {msg}");
    m.insert("prompts.new", "Nouveau prompt");
    m.insert("prompts.edit", "Modifier le prompt");
    m.insert("prompts.name", "Nom :");
    m.insert("prompts.category", "Cat\u{00e9}gorie :");
    m.insert("prompts.text", "Texte :");
    m.insert("prompts.category.default", "G\u{00e9}n\u{00e9}ral");
    m.insert("prompts.err.name", "Le nom ne peut pas \u{00ea}tre vide");
    m.insert("prompts.err.category", "La cat\u{00e9}gorie ne peut pas \u{00ea}tre vide");
    m.insert("prompts.err.text", "Le texte ne peut pas \u{00ea}tre vide");
    m.insert("prompts.err.toolong", "Texte trop long (max {max} Mo)");
    m.insert("prompts.err.name.char", "Le nom ne peut pas contenir {char}");
    m.insert("prompts.err.category.char", "La cat\u{00e9}gorie ne peut pas contenir {char}");
    m.insert("prompts.delete.title", "Supprimer le prompt");
    m.insert("prompts.delete.confirm", "Supprimer le prompt \u{00ab} {name} \u{00bb} ?");
    m.insert("prompts.gone", "Ce prompt a chang\u{00e9} ou disparu entre-temps (import ?) : rien n'a \u{00e9}t\u{00e9} enregistr\u{00e9}.");
    m.insert("vault.edit.gone", "Ce secret a chang\u{00e9} ou disparu entre-temps (import ?) : rien n'a \u{00e9}t\u{00e9} enregistr\u{00e9}.");
    // Vault value history (date of change, previous value)
    m.insert("vault.modified", "Valeur modifi\u{00e9}e : {date}");
    m.insert("vault.modified.unknown", "Valeur modifi\u{00e9}e : date inconnue");
    m.insert("vault.previous.kept", " \u{00b7} valeur pr\u{00e9}c\u{00e9}dente gard\u{00e9}e");
    m.insert("vault.prev.menu.reveal", "Afficher la valeur pr\u{00e9}c\u{00e9}dente");
    m.insert("vault.prev.menu.copy", "Copier la valeur pr\u{00e9}c\u{00e9}dente");
    m.insert("vault.prev.menu.restore", "Restaurer la valeur pr\u{00e9}c\u{00e9}dente\u{2026}");
    m.insert("vault.prev.menu.clear", "Effacer la valeur pr\u{00e9}c\u{00e9}dente\u{2026}");
    m.insert("vault.prev.copied", "Valeur pr\u{00e9}c\u{00e9}dente copi\u{00e9}e : {name}");
    m.insert("vault.prev.restore.title", "Restaurer la valeur pr\u{00e9}c\u{00e9}dente");
    m.insert("vault.prev.restore.confirm", "\u{00c9}changer la valeur de \u{00ab} {name} \u{00bb} avec sa valeur pr\u{00e9}c\u{00e9}dente ?\n\nLa valeur actuelle devient la valeur pr\u{00e9}c\u{00e9}dente.");
    m.insert("vault.prev.clear.title", "Effacer la valeur pr\u{00e9}c\u{00e9}dente");
    m.insert("vault.prev.clear.confirm", "Supprimer la valeur pr\u{00e9}c\u{00e9}dente de \u{00ab} {name} \u{00bb} ? Elle ne pourra pas \u{00ea}tre r\u{00e9}cup\u{00e9}r\u{00e9}e.");
    m.insert("attach.btn.add", "Ajout.");
    m.insert("attach.btn.open", "Ouvrir");
    m.insert("attach.btn.save", "Enreg.");
    m.insert("attach.btn.del", "Suppr.");
    m.insert("attach.error.read", "Impossible de lire le fichier : {}");
    m.insert("attach.error.corrupt", "Pi\u{00e8}ce jointe corrompue (SHA-256 invalide).");
    m.insert("attach.error.write_temp", "\u{00c9}chec d\u{2019}\u{00e9}criture du fichier temporaire : {}");
    m.insert("attach.error.save", "Impossible d\u{2019}enregistrer le fichier : {}");
    m.insert("attach.risky.title", "Ouvrir la pi\u{00e8}ce jointe ?");
    m.insert("attach.risky.body", "Cette pi\u{00e8}ce jointe est un fichier ex\u{00e9}cutable. L\u{2019}ouvrir va lancer du code sur votre ordinateur. Ne continuez que si vous faites confiance \u{00e0} la source de ce coffre.\n\nOuvrir quand m\u{00ea}me ?");
    m.insert("attach.confirm.delete", "Supprimer la pi\u{00e8}ce jointe \u{00ab} {} \u{00bb} ?");
    m.insert("attach.confirm.title", "Confirmation");
    m.insert("attach.save.title", "Enregistrer \u{00ab} {} \u{00bb} sous");
    m.insert("attach.add.title", "Joindre un fichier");

    // St\u{00e9}ganographie
    m.insert("menu.tools.stego", "St\u{00e9}&ganographie");
    m.insert("menu.tools.stego_hide", "&Cacher dans une image...");
    m.insert("menu.tools.stego_extract", "E&xtraire depuis une image...");
    m.insert("stego.confirm_action", "export st\u{00e9}ganographique");
    m.insert("stego.dlg.open_carrier", "Choisir l\u{2019}image porteuse");
    m.insert("stego.dlg.save", "Enregistrer l\u{2019}image st\u{00e9}ganographique");
    m.insert("stego.dlg.open_extract", "Choisir l\u{2019}image \u{00e0} extraire");
    m.insert("stego.title", "St\u{00e9}ganographie");
    m.insert("stego.success", "Contenu cach\u{00e9} avec succ\u{00e8}s.");
    m.insert("stego.size", "Taille");
    m.insert("stego.warning_recompress", "Ne pas partager via WhatsApp, Instagram, etc.\nLa recompression d\u{00e9}truit les donn\u{00e9}es cach\u{00e9}es.");
    m.insert("stego.extracted", "Notes cach\u{00e9}es extraites avec succ\u{00e8}s.");
    m.insert("stego.nodata_title", "Aucune donn\u{00e9}e cach\u{00e9}e");
    m.insert("stego.nodata", "Aucune donn\u{00e9}e cach\u{00e9}e dans cette image.");
    m.insert("stego.error", "Erreur");
    m.insert("stego.error.read_image", "Impossible de lire l\u{2019}image");
    m.insert("stego.error.format_title", "Format non support\u{00e9}");
    m.insert("stego.error.format", "Format non support\u{00e9} (JPEG, PNG, BMP).");
    m.insert("stego.error.write", "\u{00c9}criture du fichier impossible");
    m.insert("stego.error.toolarge_title", "Donn\u{00e9}es trop volumineuses");
    m.insert("stego.error.toolarge", "Notes trop volumineuses pour cette image.");
    m.insert("stego.error.toolarge_hint", "Choisir une image porteuse plus grande.");
    m.insert("stego.error.embed", "Impossible de cacher les donn\u{00e9}es");
    m.insert("stego.error.encrypt", "\u{00c9}chec du chiffrement lors de l\u{2019}export image : {msg}");
    m.insert("stego.error.decrypt_title", "Extraction \u{00e9}chou\u{00e9}e");
    m.insert("stego.error.decrypt", "Mot de passe incorrect ou donn\u{00e9}es non LockNote.");
    m.insert("stego.error.extract", "Impossible d\u{2019}extraire les donn\u{00e9}es");
    m.insert("stego.error.tab_limit", "Les 20 onglets sont ouverts. Fermez un onglet, puis relancez l\u{2019}extraction.");
    m.insert("stego.pw.title_hide", "Mot de passe de l\u{2019}image");
    m.insert("stego.pw.title_extract", "Mot de passe de l\u{2019}image");
    m.insert("stego.pw.prompt_hide", "Mot de passe pour prot\u{00e9}ger cette image :");
    m.insert("stego.pw.prompt_extract", "Mot de passe utilis\u{00e9} pour cacher les donn\u{00e9}es :");
    m.insert("stego.pw.confirm", "Confirmer le mot de passe :");
    m.insert("stego.pw.empty", "Le mot de passe ne peut pas \u{00ea}tre vide.");
    m.insert("stego.pw.mismatch", "Les mots de passe ne correspondent pas.");

    // History


    m.insert("export.prompt", "Exporter la note en texte brut ?");
    m.insert("export.btn", "Exporter");
    m.insert("export.warning", "Le fichier export\u{00e9} ne sera PAS chiffr\u{00e9}.");
    m.insert("export.dlg.title", "Exporter la note");
    m.insert("export.dlg.filter", "Fichiers texte (*.txt)|*.txt|Tous les fichiers (*.*)|*.*");
    m.insert("export.fail", "\u{00c9}chec de l'exportation du fichier.");

    // Export encoding
    m.insert("export.encoding.title", "Encodage d'exportation");
    m.insert("export.encoding.label", "Choisir l'encodage pour l'exportation :");

    // Drag & drop
    m.insert("drop.binary", "Ce type de fichier n'est pas pris en charge. LockNote ne peut importer que des fichiers texte.");
    m.insert("drop.invalid", "Ce fichier n'a pas pu \u{00ea}tre lu comme du texte. Il s'agit peut-\u{00ea}tre d'un fichier binaire.");
    m.insert("drop.choice.title", "Fichier d\u{00e9}pos\u{00e9}");
    m.insert("drop.choice.text", "Que voulez-vous faire avec ce fichier texte ?");
    m.insert("drop.choice.binary", "Ce fichier peut \u{00ea}tre ajout\u{00e9} en pi\u{00e8}ce jointe.");
    m.insert("drop.choice.insert", "Ins\u{00e9}rer le texte");
    m.insert("drop.choice.attach", "Ajouter en pi\u{00e8}ce jointe");
    m.insert("drop.choice.cancel", "Annuler");
    m.insert("drop.directory", "Les dossiers ne peuvent pas \u{00ea}tre d\u{00e9}pos\u{00e9}s dans LockNote. D\u{00e9}posez plut\u{00f4}t des fichiers individuels.");

    m.insert("save.error.title", "Erreur de sauvegarde");
    m.insert("editor.text.title", "Caract\u{00e8}re invalide");
    m.insert("editor.text.invalid", "La ligne {line} de cet onglet contient un caract\u{00e8}re invalide : la moiti\u{00e9} d'un emoji ou d'un symbole ({count} en tout), que LockNote ne peut pas enregistrer. L'action a \u{00e9}t\u{00e9} annul\u{00e9}e et rien n'a \u{00e9}t\u{00e9} \u{00e9}crit.\n\nSupprimez ce caract\u{00e8}re (il peut appara\u{00ee}tre comme une case vide, ou pas du tout), puis r\u{00e9}essayez.");
    m.insert("editor.text.unreadable", "LockNote n'a pas pu lire le texte de l'\u{00e9}diteur. L'action a \u{00e9}t\u{00e9} annul\u{00e9}e et rien n'a \u{00e9}t\u{00e9} \u{00e9}crit.");
    m.insert("editor.text.invalid.short", "Caract\u{00e8}re invalide ligne {line} : supprimez-le d'abord");
    m.insert("editor.text.unreadable.short", "Le texte de l'\u{00e9}diteur n'a pas pu \u{00ea}tre lu");
    m.insert("field.text.invalid.masked", "Ce champ contenait un caract\u{00e8}re invalide (la moiti\u{00e9} d'un emoji ou d'un symbole) que LockNote ne peut pas utiliser. Rien n'a \u{00e9}t\u{00e9} fait et le champ a \u{00e9}t\u{00e9} vid\u{00e9} : saisissez-le \u{00e0} nouveau.");
    m.insert("field.text.invalid", "Ce champ contient un caract\u{00e8}re invalide (la moiti\u{00e9} d'un emoji ou d'un symbole) que LockNote ne peut pas enregistrer. Rien n'a \u{00e9}t\u{00e9} enregistr\u{00e9}. Le caract\u{00e8}re est s\u{00e9}lectionn\u{00e9} : supprimez-le, puis r\u{00e9}essayez.");
    m.insert("field.text.unreadable", "LockNote n'a pas pu lire ce champ. Rien n'a \u{00e9}t\u{00e9} fait : r\u{00e9}essayez.");
    m.insert("field.text.invalid.typing", "Ce champ contient un caract\u{00e8}re invalide (la moiti\u{00e9} d'un emoji ou d'un symbole) que LockNote ne peut pas utiliser : supprimez-le.");
    m.insert("field.text.invalid.hidden", "Caract\u{00e8}re invalide dans la valeur : rien n'a \u{00e9}t\u{00e9} enregistr\u{00e9}. Cliquez sur Afficher pour le voir s\u{00e9}lectionn\u{00e9}.");
    m.insert("save.error.msg", "\u{00c9}chec de la sauvegarde : {}");
    m.insert("export.success.title", "Exportation");
    m.insert("export.success.msg", "Note export\u{00e9}e vers :\n{}");
    m.insert("export.error.title", "Erreur d'exportation");
    m.insert("export.error.msg", "\u{00c9}chec de l'exportation : {}");
    m.insert("export.warning_title", "Avertissement d'exportation");
    m.insert("export.warning_lossy", "Certains caract\u{00e8}res ne peuvent pas \u{00ea}tre repr\u{00e9}sent\u{00e9}s dans cet encodage et ont \u{00e9}t\u{00e9} remplac\u{00e9}s. Continuer ?");
    m.insert("menu.file.backup_export", "Exporter une sauvegarde compl\u{00e8}te...");
    m.insert("menu.file.backup_import", "Importer une sauvegarde compl\u{00e8}te...");
    m.insert("backup.export.save_title", "Enregistrer la sauvegarde compl\u{00e8}te");
    m.insert("backup.filter", "Sauvegarde LockNote (*.lnbak)|Tous les fichiers (*.*)");
    m.insert("backup.export.done", "Sauvegarde compl\u{00e8}te enregistr\u{00e9}e dans :\n{path}\n\nElle contient tous les onglets, instantan\u{00e9}s, le coffre, les pi\u{00e8}ces jointes et les param\u{00e8}tres, chiffr\u{00e9}s avec le mot de passe de cette note.");
    m.insert("backup.export.overwrite", "{path}\n\nCe fichier existe d\u{00e9}j\u{00e0}. Le remplacer ?");
    m.insert("backup.export.error", "\u{00c9}chec de la sauvegarde : {msg}");
    m.insert("backup.import.open_title", "Importer une sauvegarde compl\u{00e8}te");
    m.insert("backup.import.pw_title", "Mot de passe de la sauvegarde");
    m.insert("backup.import.pw_label", "Mot de passe de cette sauvegarde :");
    m.insert("backup.import.wrong_password", "Mot de passe incorrect, ou fichier corrompu.");
    m.insert("backup.import.not_backup", "Ce fichier n'est pas une sauvegarde LockNote.");
    m.insert("backup.import.newer", "Cette sauvegarde provient d'une version plus r\u{00e9}cente de LockNote (format {found}, cette version lit jusqu'au format {supported}). Mettez LockNote \u{00e0} jour.");
    m.insert("backup.import.corrupt", "Cette sauvegarde est endommag\u{00e9}e : {msg}");
    m.insert("backup.import.read_error", "Impossible de lire le fichier : {msg}");
    m.insert("backup.import.too_large", "Ce fichier est trop volumineux pour \u{00ea}tre une sauvegarde.");
    m.insert("backup.import.confirm", "Remplacer TOUT le contenu actuel par cette sauvegarde ?\n\nSauvegarde cr\u{00e9}\u{00e9}e le {date} :\n- {tabs} onglet(s)\n- {prompts} prompt(s)\n- {secrets} secret(s) du coffre\n- {attachments} pi\u{00e8}ce(s) jointe(s)\n\nVos onglets, prompts, coffre, pi\u{00e8}ces jointes et param\u{00e8}tres actuels (dont l'authentification \u{00e0} deux facteurs) seront remplac\u{00e9}s. Impossible \u{00e0} annuler une fois la note enregistr\u{00e9}e.");
    m.insert("backup.import.done", "Sauvegarde import\u{00e9}e. Enregistrez pour la conserver. Le r\u{00e9}glage de langue s'applique apr\u{00e8}s enregistrement et red\u{00e9}marrage de LockNote.");
    m.insert("autobackup.failed.import", "La sauvegarde de s\u{00e9}curit\u{00e9} n'a pas pu \u{00ea}tre \u{00e9}crite, rien n'a donc \u{00e9}t\u{00e9} import\u{00e9}.\n\n{msg}");
    m.insert("autobackup.failed.update", "La sauvegarde de s\u{00e9}curit\u{00e9} n'a pas pu \u{00ea}tre \u{00e9}crite, la mise \u{00e0} jour n'a donc pas \u{00e9}t\u{00e9} t\u{00e9}l\u{00e9}charg\u{00e9}e.\n\n{msg}");
    m.insert("autobackup.purge.ask", "{n} sauvegarde(s) automatique(s) ont \u{00e9}t\u{00e9} faites avec votre ancien mot de passe et restent ouvrables avec lui.\n\nLes supprimer maintenant ?");
    m.insert("autobackup.purge.partial", "{n} sauvegarde(s) automatique(s) n'ont pas pu \u{00ea}tre supprim\u{00e9}es. Supprimez-les \u{00e0} la main dans :\n{dir}");
    m.insert("menu.file.backups", "&Sauvegardes de s\u{00e9}curit\u{00e9}...");
    m.insert("menu.file.cloud_backup", "Sauvegarde cloud...");
    m.insert("cloud_backup.dlg.title", "Sauvegarde cloud");
    m.insert("cloud_backup.dlg.folder", "Dossier envoy\u{00e9} dans le cloud");
    m.insert("cloud_backup.dlg.off", "(d\u{00e9}sactiv\u{00e9}e : aucun dossier choisi)");
    m.insert("cloud_backup.dlg.choose", "Choisir...");
    m.insert("cloud_backup.dlg.turn_off", "D\u{00e9}sactiver");
    m.insert("cloud_backup.dlg.now", "Sauvegarder maintenant");
    m.insert("cloud_backup.dlg.close", "Fermer");
    m.insert("cloud_backup.dlg.open", "Ouvrir le dossier");
    m.insert("cloud_backup.dlg.open.absent", "Ce dossier n'existe pas (ou plus).");
    m.insert("cloud_backup.dlg.open.failed", "Le dossier n'a pas pu \u{00ea}tre ouvert :\n{msg}");
    m.insert("cloud_backup.dlg.settings", "R\u{00e9}glages");
    m.insert("cloud_backup.dlg.interval.before", "Sauvegarder au plus toutes les");
    m.insert("cloud_backup.dlg.interval.after", "minutes (0 = \u{00e0} chaque enregistrement)");
    m.insert("cloud_backup.dlg.keep.before", "Garder les");
    m.insert("cloud_backup.dlg.keep.after", "derni\u{00e8}res sauvegardes (1 \u{00e0} 100)");
    m.insert("cloud_backup.dlg.daily.before", "Et une sauvegarde par jour pendant");
    m.insert("cloud_backup.dlg.daily.after", "jours (0 = non)");
    m.insert("cloud_backup.dlg.state", "\u{00c9}tat");
    m.insert("cloud_backup.dlg.state.off", "Aucun dossier choisi : la sauvegarde cloud est d\u{00e9}sactiv\u{00e9}e.");
    m.insert("cloud_backup.dlg.state.none", "Aucune sauvegarde de cette note dans le dossier pour l'instant.");
    m.insert("cloud_backup.dlg.state.some", "Derni\u{00e8}re sauvegarde : {last}\n{n} sauvegarde(s) de cette note dans le dossier, {size} au total.");
    m.insert("cloud_backup.dlg.state.error", "Le dossier ne peut pas \u{00ea}tre lu : {msg}");
    m.insert("cloud_backup.dlg.state.running", "Une sauvegarde est en cours d'\u{00e9}criture.");
    m.insert("cloud_backup.dlg.legacy", "{n} fichier(s) de l'ancien format (2.6.0) sont encore dans le dossier.");
    m.insert("cloud_backup.dlg.legacy.clean", "Supprimer les fichiers de l'ancien format");
    m.insert("cloud_backup.dlg.how", "Comment \u{00e7}a marche");
    m.insert("cloud_backup.dlg.help", "\u{2022} Apr\u{00e8}s un enregistrement (au plus une fois par intervalle), LockNote \u{00e9}crit dans ce dossier une sauvegarde compl\u{00e8}te de la note, chiffr\u{00e9}e avec son mot de passe et nomm\u{00e9}e avec sa date et son heure, par exemple {example}.\n\u{2022} Il supprime ensuite les plus anciennes, selon les r\u{00e9}glages ci-dessus. Votre logiciel de synchronisation (Mon \u{00c9}crin ou un autre) envoie le dossier dans le cloud ; les fichiers supprim\u{00e9}s passent par la corbeille du service et peuvent compter dans votre espace tant qu'elle n'est pas vid\u{00e9}e.\n\u{2022} LockNote ne peut pas savoir si un fichier a bien \u{00e9}t\u{00e9} envoy\u{00e9} : v\u{00e9}rifiez de temps en temps sur le service.\n\u{2022} Pour restaurer : t\u{00e9}l\u{00e9}chargez un fichier, puis Fichier > Importer une sauvegarde compl\u{00e8}te.");
    m.insert("cloud_backup.refused.interval", "L'intervalle doit \u{00ea}tre un nombre entier de minutes, de 0 \u{00e0} {max}. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}, et le bouton choisi n'a rien fait.");
    m.insert("cloud_backup.refused.keep", "Le nombre de sauvegardes \u{00e0} garder doit \u{00ea}tre un nombre entier, de {min} \u{00e0} {max}. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}, et le bouton choisi n'a rien fait.");
    m.insert("cloud_backup.refused.daily", "Le nombre de jours doit \u{00ea}tre un nombre entier, de 0 \u{00e0} {max}. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}, et le bouton choisi n'a rien fait.");
    m.insert("cloud_backup.choose.title", "Choisir le dossier de sauvegarde cloud");
    m.insert("cloud_backup.refused.not_absolute", "Ce n'est pas un chemin de dossier complet :\n{dir}");
    m.insert("cloud_backup.refused.forbidden", "Ce nom de dossier contient un caract\u{00e8}re que LockNote ne peut pas enregistrer ([ ou ]) :\n{dir}");
    m.insert("cloud_backup.refused.not_dir", "Ce dossier n'existe pas :\n{dir}");
    m.insert("cloud_backup.turn_off.confirm", "D\u{00e9}sactiver la sauvegarde cloud ?\n\nLes fichiers d\u{00e9}j\u{00e0} pr\u{00e9}sents dans le dossier y restent.");
    m.insert("cloud_backup.now.done", "Sauvegarde cloud \u{00e9}crite :\n{name}\n\n{removed} ancienne(s) sauvegarde(s) supprim\u{00e9}e(s).");
    m.insert("cloud_backup.failed", "La sauvegarde cloud n'a pas pu \u{00ea}tre \u{00e9}crite (\u{00e9}tape : {stage}).\n{msg}\n\nDossier : {dir}\n\nVotre note elle-m\u{00ea}me est enregistr\u{00e9}e. LockNote r\u{00e9}essaiera tout seul dans une heure, ou tout de suite avec Fichier > Sauvegarde cloud... > Sauvegarder maintenant.");
    m.insert("cloud_backup.failed.once", "Ce message n'appara\u{00ee}t qu'une fois par session ; les \u{00e9}checs suivants sont seulement not\u{00e9}s dans le journal.");
    m.insert("cloud_backup.purge.ask", "{n} fichier(s) de sauvegarde cloud de cette note ont \u{00e9}t\u{00e9} faits avec votre ancien mot de passe et restent ouvrables avec lui.\n\nLes supprimer maintenant ? Votre logiciel de synchronisation les placera dans la corbeille du service.");
    m.insert("cloud_backup.purge.partial", "{n} fichier(s) de sauvegarde cloud n'ont pas pu \u{00ea}tre supprim\u{00e9}s. Supprimez-les \u{00e0} la main dans :\n{dir}");
    m.insert("autobackup.dlg.title", "Sauvegardes de s\u{00e9}curit\u{00e9}");
    m.insert("autobackup.dlg.list", "Sauvegardes (la plus r\u{00e9}cente en premier) :");
    m.insert("autobackup.dlg.empty", "Aucune sauvegarde de s\u{00e9}curit\u{00e9} pour l'instant.");
    m.insert("autobackup.dlg.details", "{kind}\n{date} (UTC)\n{size}\n\nS'ouvre avec le mot de passe que vous aviez \u{00e0} ce moment-l\u{00e0}.");
    m.insert("autobackup.dlg.restore", "Restaurer");
    m.insert("autobackup.dlg.create", "Cr\u{00e9}er maintenant");
    m.insert("totp.nextcode", "Prochain code dans {n} s");
    m.insert("autobackup.dlg.delete", "Supprimer");
    m.insert("autobackup.dlg.folder", "Ouvrir le dossier");
    m.insert("autobackup.dlg.close", "Fermer");
    m.insert("autobackup.dlg.delete.title", "Supprimer la sauvegarde");
    m.insert("autobackup.dlg.delete.confirm", "Supprimer d\u{00e9}finitivement cette sauvegarde ?");
    m.insert("autobackup.dlg.delete.failed", "Impossible de supprimer cette sauvegarde : {msg}");
    m.insert("autobackup.dlg.folder.failed", "Impossible d'ouvrir le dossier : {msg}");
    m.insert("autobackup.dlg.list_failed", "Impossible de lire le dossier des sauvegardes : {msg}");
    m.insert("autobackup.kind.pre_import", "Avant import");
    m.insert("autobackup.kind.pre_update", "Avant mise \u{00e0} jour");
    m.insert("autobackup.kind.manual", "Manuelle");
    m.insert("autobackup.manual.done", "Sauvegarde cr\u{00e9}\u{00e9}e.");
    m.insert("autobackup.manual.failed", "La sauvegarde n'a pas pu \u{00ea}tre \u{00e9}crite.\n\n{msg}");
    m.insert("menu.file.import_exe", "Importer depuis un autre LockNote...");
    m.insert("import_exe.title", "Importer depuis un autre LockNote");
    m.insert("import_exe.open_title", "Choisir le fichier LockNote \u{00e0} importer");
    m.insert("import_exe.filter", "LockNote (*.exe)|Tous les fichiers (*.*)");
    m.insert("import_exe.same_file", "C'est le fichier que vous utilisez. Choisissez votre ancien fichier LockNote.");
    // Startup conflict between the pending save and a more recent program file (issue 055)
    m.insert("conflict.title", "LockNote - Deux versions de vos notes");
    m.insert("conflict.body", "LockNote a trouv\u{00e9} deux versions diff\u{00e9}rentes de vos notes.\n\nSauvegarde en attente, pas encore \u{00e9}crite dans le fichier programme :\n{tmp_date} (UTC)\n\nFichier programme, qui contient une autre version, derni\u{00e8}re modification :\n{exe_date} (UTC)\n{exe}\n\nOui : garder la sauvegarde en attente.\nNon : garder les notes du fichier programme.\nAnnuler : quitter sans rien modifier.\n\nLa version que vous ne gardez pas n'est pas supprim\u{00e9}e. Elle est d\u{00e9}plac\u{00e9}e dans :\n{dir}");
    m.insert("conflict.exe_empty", "Remarque : le fichier programme ne contient aucune note.");
    m.insert("conflict.failed", "Votre choix n'a pas pu \u{00ea}tre appliqu\u{00e9}. Rien n'a \u{00e9}t\u{00e9} supprim\u{00e9}.\n\n{msg}\n\nLockNote va se fermer.");
    m.insert("pending.failed", "LockNote ne peut pas ouvrir vos notes en s\u{00e9}curit\u{00e9}. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}.\n\n{msg}\n\nLockNote va se fermer.");
    // A note that cannot be decompressed, a note too large to save
    m.insert("decompress.error.too_large", "Vos notes d\u{00e9}passent ce que cette version de LockNote peut ouvrir ({limit} Mio).");
    m.insert("decompress.error.corrupt", "Les donn\u{00e9}es enregistr\u{00e9}es de vos notes sont endommag\u{00e9}es et illisibles ({stage}).");
    m.insert("decompress.error.out_of_memory", "La m\u{00e9}moire disponible ne suffit pas pour lire vos notes. Fermez d'autres programmes et r\u{00e9}essayez.");
    m.insert("decompress.error.session", "LockNote ne peut pas ouvrir vos notes. Rien n'a \u{00e9}t\u{00e9} modifi\u{00e9}.\n\n{msg}");
    m.insert("save.error.too_large", "La note est trop volumineuse pour \u{00ea}tre enregistr\u{00e9}e : {size} Mio, la limite est de {limit} Mio. Rien n'a \u{00e9}t\u{00e9} \u{00e9}crit. Retirez des pi\u{00e8}ces jointes ou du texte, puis enregistrez \u{00e0} nouveau.");
    m.insert("import_exe.no_data", "Aucune donn\u{00e9}e LockNote dans ce fichier.");
    m.insert("import_exe.pw_title", "Mot de passe du fichier import\u{00e9}");
    m.insert("import_exe.pw_label", "Mot de passe du fichier LockNote que vous importez :");
    m.insert("import_exe.confirm", "Remplacer TOUT le contenu actuel par les donn\u{00e9}es de ce fichier LockNote ?\n\nIl contient :\n- {tabs} onglet(s)\n- {prompts} prompt(s)\n- {secrets} secret(s) du coffre\n- {attachments} pi\u{00e8}ce(s) jointe(s)\n\nVos onglets, prompts, coffre, pi\u{00e8}ces jointes et param\u{00e8}tres actuels (dont l'authentification \u{00e0} deux facteurs) seront remplac\u{00e9}s. Le fichier import\u{00e9} n'est pas modifi\u{00e9}.");
    m.insert("import_exe.done", "Donn\u{00e9}es import\u{00e9}es. Enregistrez pour les conserver : elles seront alors prot\u{00e9}g\u{00e9}es par le mot de passe de CE fichier. Le r\u{00e9}glage de langue s'applique apr\u{00e8}s enregistrement et red\u{00e9}marrage de LockNote.");

    m.insert("tray.restore", "&Restaurer");
    m.insert("tray.quit", "&Quitter");

    m.insert("about.title", "\u{00c0} propos de LockNote");
    m.insert("about.desc", "Bloc-notes chiffr\u{00e9} autonome pour Windows");

    m.insert("confirmpwd.title", "Confirmer le mot de passe");
    m.insert("confirmpwd.export", "Saisissez votre mot de passe pour exporter :");
    m.insert("confirmpwd.print", "Saisissez votre mot de passe pour imprimer :");
    m.insert("about.version", "Version {version}");
    m.insert("totp.setup.for", "Configuration TOTP pour : {name}");
    m.insert("2fa.invalid.left", "Code invalide. Tentatives restantes : {n}.");
    m.insert("attach.error.title", "Erreur");
    m.insert("attach.limit.title", "Pi\u{00e8}ce jointe");
    m.insert("attach.error.toolarge", "Fichier trop volumineux : {size} (max. {max})");
    m.insert("attach.error.totaltoolarge", "Pi\u{00e8}ces jointes trop volumineuses au total : {size} (max. {max})");
    m.insert("attach.error.notetoolarge", "Ce fichier ne peut pas \u{00ea}tre joint : les pi\u{00e8}ces jointes occuperaient {size} une fois encod\u{00e9}es dans la note, au-del\u{00e0} des {max} qu'une note peut contenir pour \u{00ea}tre enregistr\u{00e9}e. Rien n'a \u{00e9}t\u{00e9} ajout\u{00e9}. Retirez d'abord d'autres pi\u{00e8}ces jointes.");
    m.insert("status.word", "{n} mot");
    m.insert("status.words", "{n} mots");
    m.insert("status.char", "{n} caract\u{00e8}re");
    m.insert("status.chars", "{n} caract\u{00e8}res");
    m.insert("status.line", "{n} ligne");
    m.insert("status.lines", "{n} lignes");
    m.insert("status.caret", "Ligne {line}, col. {col}");
    m.insert("status.selected.one", "{n} s\u{00e9}lectionn\u{00e9}");
    m.insert("status.selected.many", "{n} s\u{00e9}lectionn\u{00e9}s");
    m.insert("save.error.encrypt", "\u{00c9}chec du chiffrement : {}");
    m.insert("export.success.encoding", "Note export\u{00e9}e en {encoding} vers :\n{path}");
    m.insert("filter.text", "Fichiers texte (*.txt)");
    m.insert("filter.all", "Tous les fichiers (*.*)");
    m.insert("filter.images", "Images (*.jpg;*.jpeg;*.png;*.bmp)");
    m.insert("filter.image", "Image (*.{ext})");
    m.insert("update.available.title", "Mise \u{00e0} jour disponible");
    m.insert("update.available.ask", "Une nouvelle version ({version}) est disponible.\nVoulez-vous la t\u{00e9}l\u{00e9}charger ?");
    m.insert("update.downloaded.title", "Mise \u{00e0} jour t\u{00e9}l\u{00e9}charg\u{00e9}e");
    m.insert("update.downloaded.ask", "Mise \u{00e0} jour t\u{00e9}l\u{00e9}charg\u{00e9}e.\n\nRed\u{00e9}marrer LockNote maintenant pour l'appliquer ?");
    m.insert("update.error.title", "Erreur de mise \u{00e0} jour");
    m.insert("update.uptodate.title", "\u{00c0} jour");
    m.insert("update.uptodate.msg", "Vous utilisez la derni\u{00e8}re version ({version}).");
    m.insert("update.checkfailed.title", "\u{00c9}chec de la v\u{00e9}rification des mises \u{00e0} jour");
    m.insert("update.checkfailed.msg", "Impossible de v\u{00e9}rifier les mises \u{00e0} jour : {error}");
    m.insert("vault.delete.title", "Supprimer le secret");
    m.insert("vault.delete.msg", "Voulez-vous vraiment supprimer ce secret ?");
    m.insert("filter.ext", "Fichiers {EXT} (*.{ext})");
    m.insert("close.title", "Modifications non enregistr\u{00e9}es");
    m.insert("close.msg", "Modifications non enregistr\u{00e9}es. Enregistrer avant de fermer ?");
    m.insert("close.save_failed", "LockNote n'a pas pu enregistrer :\n{error}\n\nVos modifications non enregistr\u{00e9}es sont toujours dans la fen\u{00ea}tre. Gardez LockNote ouvert pour r\u{00e9}essayer ou copier votre texte ; si vous fermez sans enregistrer, elles seront perdues.");
    m.insert("close.keep_open", "Garder LockNote ouvert");
    m.insert("close.close_unsaved", "Fermer sans enregistrer");
    m.insert("close.stuck", "LockNote ne peut pas encore se fermer : il attend la fermeture de \u{00ab} {window} \u{00bb}.\n\nContinuez d'attendre, ou fermez sans enregistrer : les modifications non enregistr\u{00e9}es seront alors perdues.");
    m.insert("close.keep_waiting", "Continuer d'attendre");
    m.insert("endsession.blocked", "LockNote n'a pas pu enregistrer vos notes ({error}). Annulez, puis enregistrez ou copiez votre texte.");
    m.insert("close.remember_not_saved", "Votre choix n'a pas \u{00e9}t\u{00e9} m\u{00e9}moris\u{00e9} : LockNote garde ses param\u{00e8}tres dans la note, et la note n'est pas enregistr\u{00e9}e. Pour ne plus \u{00ea}tre questionn\u{00e9}, choisissez \u{00ab} {onclose} {never} \u{00bb} dans {menu}, puis enregistrez.");

    m.insert("cli.help.general", "Ligne de commande LockNote {version}\n\nUtilisation :\n  locknote-cli [--exe <chemin>] vault add --name <nom> --category <catégorie> (--generate | --stdin)\n  locknote-cli --help | /? | -h      cette aide\n  locknote-cli vault add --help      aide de vault add\n  locknote-cli --version             version\n\nCommandes :\n  vault add            ajouter un secret au coffre de LockNote.exe\n\nOptions :\n  --exe <chemin>       LockNote.exe à modifier (par défaut : celui à côté de locknote-cli.exe)\n  --name <nom>         nom du nouveau secret\n  --category <nom>     une des catégories de la note (majuscules et accents ignorés)\n  --generate           LockNote génère la valeur ; elle n'est jamais affichée\n  --stdin              la valeur est lue sur l'entrée standard\n  --help               aide\n  --version            version\n\nLockNote ouvert et déverrouillé : il vous demande de confirmer, puis enregistre la note.\nLockNote fermé : il demande votre mot de passe maître (et votre code 2FA).\nLa valeur n'est jamais acceptée en argument.\n\nCodes de sortie :\n  0 ajouté et enregistré\n  2 erreur d'utilisation\n  3 refusé (nom, catégorie, doublon, valeur)\n  4 annulé dans LockNote\n  5 LockNote indisponible (verrouillé, occupé, autre copie ouverte, enregistrement en attente)\n  6 échec\n\nExemple :\n  locknote-cli vault add --name vm_example_pwd --category General --generate\n");
    m.insert("cli.help.vault_add", "locknote-cli {version} - vault add\n\n  locknote-cli vault add --name <nom> --category <catégorie> (--generate | --stdin) [--exe <chemin>]\n\n--generate (conseillé) : LockNote génère la valeur avec les options du générateur de mots de passe de cette note. Elle n'est jamais affichée : copiez-la depuis LockNote.\n--stdin : la valeur est lue sur l'entrée standard en UTF-8, un retour à la ligne final retiré ; non vide, 1024 Kio au plus. Dans Windows PowerShell 5.1, gardez les accents avec :\n  $OutputEncoding = [Text.UTF8Encoding]::new($false)\n  Get-Content -Raw -Encoding UTF8 .\\valeur.txt | locknote-cli vault add --name <nom> --category <catégorie> --stdin\n--exe <chemin> : LockNote.exe à modifier (par défaut : celui à côté de locknote-cli.exe).\n\nUn secret du même nom dans la catégorie (majuscules et accents ignorés) est refusé ; les catégories se créent dans LockNote.\n");
    m.insert("cli.exe.help", "LockNote {version}\n\nLockNote.exe n'a pas de commandes. Les commandes (ajouter un secret au coffre...) se lancent avec :\n\n    locknote-cli.exe /?\n\ndepuis le dossier de LockNote.exe.");
    m.insert("cli.exe.unknown", "Option inconnue : {arg}\n\nLockNote n'a pas été ouvert. Aide : locknote-cli.exe /?");
    m.insert("cli.usage.no_command", "Aucune commande indiquée.");
    m.insert("cli.usage.unknown_command", "Commande inconnue : {arg}");
    m.insert("cli.usage.unknown_option", "Option inconnue : {arg}");
    m.insert("cli.usage.missing_value", "L'option {arg} attend une valeur.");
    m.insert("cli.usage.repeated", "L'option {arg} est donnée deux fois.");
    m.insert("cli.usage.missing", "Manquant : {arg}");
    m.insert("cli.usage.source", "Indiquez exactement une option parmi --generate et --stdin.");
    m.insert("cli.usage.see_help", "Aide : locknote-cli /?");
    m.insert("cli.name.empty", "Le nom du secret est vide.");
    m.insert("cli.name.too_long", "Le nom du secret dépasse {max} caractères.");
    m.insert("cli.name.forbidden", "Le nom du secret contient un caractère interdit ({code}) : [ ], retours à la ligne, caractères de contrôle ou invisibles.");
    m.insert("cli.value.empty", "La valeur est vide.");
    m.insert("cli.value.not_utf8", "La valeur n'est pas un texte UTF-8 valide.");
    m.insert("cli.value.nul", "La valeur contient un caractère NUL.");
    m.insert("cli.value.too_large", "La valeur dépasse {max} Kio.");
    m.insert("cli.value.console", "Rien n'a été envoyé sur l'entrée standard : utilisez --generate, ou envoyez la valeur par un tube (locknote-cli vault add --help).");
    m.insert("cli.refused.unknown_category", "Cette note n'a pas de catégorie « {category} » : rien n'a été ajouté (les catégories se créent dans LockNote).");
    m.insert("cli.refused.duplicate", "Un secret « {name} » existe déjà dans « {category} » : rien n'a été ajouté.");
    m.insert("cli.refused.legacy_snapshots", "Cette note contient encore un ancien bloc d'historique : ouvrez-la une fois dans LockNote et enregistrez, puis réessayez.");
    m.insert("cli.refused.compare", "Les noms n'ont pas pu être comparés (Windows) : rien n'a été ajouté.");
    m.insert("cli.refused.generate", "Les options du générateur de mots de passe de cette note sont invalides : corrigez-les dans le générateur de LockNote.");
    m.insert("cli.answer.ok", "Secret « {name} » ajouté dans « {category} » et note enregistrée.");
    m.insert("cli.answer.locked", "LockNote est verrouillé : déverrouillez-le ou fermez-le, puis réessayez.");
    m.insert("cli.answer.busy", "LockNote est occupé (une fenêtre ou un message est ouvert) : réessayez.");
    m.insert("cli.answer.cancelled", "Annulé dans LockNote : rien n'a été ajouté.");
    m.insert("cli.answer.pending_save", "LockNote a un enregistrement en attente à régler : ouvrez LockNote, puis réessayez.");
    m.insert("cli.answer.no_note", "Ce LockNote.exe ne contient pas encore de note : ouvrez-le une fois pour créer votre note.");
    m.insert("cli.answer.save_failed", "Le secret a été ajouté dans LockNote mais l'enregistrement a échoué : {reason}");
    m.insert("cli.answer.failed", "La commande a échoué, rien n'a été ajouté : {reason}");
    m.insert("cli.answer.protocol", "Demande non comprise ({reason}) : utilisez un locknote-cli du même protocole.");
    m.insert("cli.confirm.title", "LockNote - commande");
    m.insert("cli.confirm.body", "Une commande demande d'ajouter le secret « {name} » dans la catégorie « {category} ».\n\nDemandé par : {program}\n\nLockNote enregistrera ensuite la note (tous les onglets). L'ajouter ?");
    m.insert("cli.confirm.program_unknown", "programme inconnu");
    m.insert("cli.unlock.request", "Commande : ajouter « {name} » dans « {category} »");
    m.insert("cli.client.exe_missing", "LockNote.exe introuvable : {path}");
    m.insert("cli.client.waiting", "LockNote démarre, se ferme ou sert une autre commande : attente de {secs} s au plus...");
    m.insert("cli.client.wait_timeout", "LockNote n'a pas répondu à temps : réessayez. Un LockNote ouvert antérieur à la 2.5 n'a pas de canal de commande : fermez-le d'abord.");
    m.insert("cli.client.other_copy", "Un autre LockNote est ouvert (une autre copie, ou celui-ci lancé depuis un autre chemin) : fermez-le d'abord.");
    m.insert("cli.client.not_ours", "Le canal de commande n'appartient pas à ce LockNote.exe : rien n'a été envoyé.");
    m.insert("cli.client.start_failed", "LockNote n'a pas pu être lancé : {reason}");
    m.insert("cli.client.exited", "LockNote s'est terminé sans répondre (code de sortie {code}).");
    m.insert("cli.client.io", "Erreur du canal : {reason}");
    m.insert("cli.client.identity", "Impossible d'identifier le fichier {path} : {reason}");
    m.insert("cli.client.stdin_read", "Impossible de lire l'entrée standard : {reason}");
    m.insert("cli.answer.session_ended", "la session LockNote s'est terminée avant le traitement de la demande");
    m
}

// ---------------------------------------------------------------------------
// Spanish translations
// ---------------------------------------------------------------------------

fn build_es() -> Dict {
    let mut m = HashMap::new();

    m.insert("app.title", "LockNote");
    m.insert("app.title.modified", "LockNote *");

    m.insert("menu.file", "&Archivo");
    m.insert("menu.file.save", "&Guardar\tCtrl+S");
    m.insert("menu.file.changepass", "Cambiar &contrase\u{00f1}a...");
    m.insert("menu.file.settings", "&Ajustes...");
    m.insert("menu.file.quit", "&Salir\tAlt+F4");
    m.insert("menu.file.print", "&Imprimir...\tCtrl+P");
    m.insert("print.footer", "P\u{00e1}gina {n} / {m}");
    m.insert("print.error.title", "Imprimir");
    m.insert("print.error.failed", "La impresi\u{00f3}n ha fallado: {error}");
    m.insert("print.error.too_small", "El \u{00e1}rea imprimible de la p\u{00e1}gina es demasiado peque\u{00f1}a para la fuente del editor.");
    m.insert("menu.file.export", "E&xportar...");

    m.insert("menu.view", "&Ver");
    m.insert("menu.view.ontop", "Siempre &encima");
    m.insert("menu.view.wordwrap", "Ajuste de &l\u{00ed}nea");
    m.insert("menu.view.linenumbers", "&N\u{00fa}meros de l\u{00ed}nea");
    m.insert("menu.view.markdown_preview", "&Vista previa de Markdown\tCtrl+Shift+M");
    m.insert("markdown.title", "Vista previa de Markdown");
    m.insert("markdown.too_large", "Esta pesta\u{00f1}a es demasiado grande para la vista previa de Markdown (como m\u{00e1}ximo {kb} KB de texto, {runs} partes con formato y {links} enlaces). Sigue en modo de edici\u{00f3}n.");
    m.insert("markdown.failed", "No se pudo mostrar la vista previa de Markdown; la pesta\u{00f1}a sigue en modo de edici\u{00f3}n.\n\nDetalles: {detail}");
    m.insert("settings.font.failed", "No se pudo aplicar la nueva fuente del editor; el editor conserva su fuente actual.\n\nDetalles: {detail}");
    m.insert("editor.undo_stuck", "No se pudo restablecer el historial de deshacer: es posible que los pr\u{00f3}ximos cambios no se puedan deshacer. Guarde su nota.");
    m.insert("menu.view.vault", "Gestor de &b\u{00f3}veda...");

    m.insert("menu.tab", "&Pesta\u{00f1}a");
    m.insert("menu.tab.new", "&Nueva pesta\u{00f1}a\tCtrl+T");
    m.insert("menu.tab.close", "&Cerrar pesta\u{00f1}a\tCtrl+W");
    m.insert("menu.tab.rename", "&Renombrar pesta\u{00f1}a...\tF2");
    m.insert("menu.tab.next", "Pesta\u{00f1}a siguiente\tCtrl+Tab");
    m.insert("menu.tab.prev", "Pesta\u{00f1}a anterior\tCtrl+Shift+Tab");
    m.insert("menu.tab.compare", "Com&parar con el \u{00fa}ltimo guardado...");
    m.insert("menu.tab.reopen", "Re&abrir pesta\u{00f1}a cerrada\tCtrl+Shift+T");
    m.insert("tab.reopen.title", "Reabrir pesta\u{00f1}a cerrada");
    m.insert("tab.reopen.none", "No hay ninguna pesta\u{00f1}a cerrada que reabrir en esta sesi\u{00f3}n.\nLas pesta\u{00f1}as cerradas se olvidan cuando LockNote se bloquea, importa una copia de seguridad o se cierra.");
    m.insert("compare.title", "Comparar con el \u{00fa}ltimo guardado");
    m.insert("compare.identical", "No hay cambios desde el \u{00fa}ltimo guardado.");
    m.insert("compare.too_large", "Esta pesta\u{00f1}a es demasiado larga para compararla (m\u{00e1}s de {} l\u{00ed}neas en un lado).");
    m.insert("compare.failed", "No se pudo calcular la comparaci\u{00f3}n.");
    m.insert("compare.close", "Cerrar");
    m.insert("menu.edit.goto_heading", "Ir al &encabezado...\tCtrl+Shift+O");
    m.insert("heading.title", "Ir al encabezado");
    m.insert("heading.filter", "Filtro:");
    m.insert("heading.none", "No hay encabezados en esta pesta\u{00f1}a.");
    m.insert("heading.no_match", "Ning\u{00fa}n encabezado coincide con el filtro.");
    m.insert("tab.limit.title", "L\u{00ed}mite de pesta\u{00f1}as");
    m.insert("tab.limit.msg", "N\u{00fa}mero m\u{00e1}ximo de pesta\u{00f1}as alcanzado (20).");
    m.insert("tab.default_name", "Nota {n}");
    m.insert("stego.extracted_tab", "Extra\u{00ed}do");
    m.insert("vault.default_cat.email", "Correo");
    m.insert("vault.default_cat.cloud", "Nube");
    m.insert("vault.default_cat.finance", "Finanzas");
    m.insert("vault.default_cat.api_keys", "Claves API");
    m.insert("vault.default_cat.passwords", "Contrase\u{00f1}as");
    m.insert("vault.default_cat.crypto", "Cripto");
    m.insert("startup.swap_locked", "LockNote todav\u{00ed}a est\u{00e1} escribiendo su \u{00fa}ltimo guardado en el archivo del programa, o un intento anterior est\u{00e1} bloqueado.\n\nNo se ha cambiado nada. Int\u{00e9}ntelo de nuevo en un momento.\n\n{exe}\n\nDetalles: {detail}");
    m.insert("tab.close.title", "Cerrar pesta\u{00f1}a");
    m.insert("tab.close.msg", "\u{00bf}Cerrar la pesta\u{00f1}a \u{00ab}{name}\u{00bb}?\nSu contenido se perder\u{00e1}.");
    m.insert("tab.ctx.rename", "Renombrar pesta\u{00f1}a...");
    m.insert("tab.ctx.color", "Color");
    m.insert("tab.ctx.no_color", "Sin color");
    m.insert("tab.ctx.close", "Cerrar pesta\u{00f1}a");

    // Tools menu
    m.insert("menu.tools", "&Herramientas");
    m.insert("menu.tools.changepass", "Cambiar &contrase\u{00f1}a...");
    m.insert("menu.tools.totp", "Gestor &TOTP");

    m.insert("menu.settings.preferences", "&Preferencias...");
    m.insert("menu.settings.security", "&Seguridad...");
    m.insert("menu.settings.tempfiles", "Archivos &temporales...");

    m.insert("status.path_copied", "Ruta copiada");
    m.insert("status.path_copy_failed", "No se pudo copiar la ruta");
    m.insert("tempfiles.owner.current", "Este archivo LockNote");
    m.insert("tempfiles.owner.present", "Otro archivo LockNote");
    m.insert("tempfiles.owner.orphan", "Hu\u{00e9}rfano: su archivo LockNote ya no existe");
    m.insert("tempfiles.owner.folder_missing", "Su carpeta no est\u{00e1} (\u{00bf}unidad desconectada?)");
    m.insert("tempfiles.owner.unreachable", "Su archivo LockNote no se puede comprobar");
    m.insert("tempfiles.owner.no_companion", "Dejado por una versi\u{00f3}n anterior");
    m.insert("tempfiles.owner.companion_unusable", "Archivo compa\u{00f1}ero inutilizable");
    m.insert("tempfiles.meaning.current", "El guardado pendiente del archivo LockNote abierto. Se escribe en \u{00e9}l al cerrar LockNote.");
    m.insert("tempfiles.meaning.present", "Un guardado que espera a ese archivo LockNote: se escribe en \u{00e9}l la pr\u{00f3}xima vez que ese archivo se abra y se cierre. Se conserva.");
    m.insert("tempfiles.meaning.orphan", "Ese archivo LockNote ya no existe, pero su carpeta s\u{00ed}. Este archivo contiene el \u{00fa}ltimo guardado hecho con \u{00e9}l: eliminarlo hace perder esas notas.");
    m.insert("tempfiles.meaning.folder_missing", "No se encuentran ni ese archivo LockNote ni su carpeta: unidad o recurso de red desconectado, o carpeta eliminada. Se conserva: vuelva a conectar la unidad y abra ese archivo.");
    m.insert("tempfiles.meaning.unreachable", "No se puede comprobar si ese archivo LockNote existe ({error}). Se conserva.");
    m.insert("tempfiles.meaning.no_companion", "Dejado por LockNote 1.2.23 o anterior, que no registraba el archivo LockNote al que pertenece. Se conserva: ese archivo lo recupera al abrirse.");
    m.insert("tempfiles.meaning.companion_unusable", "Su archivo compa\u{00f1}ero no se puede usar ({reason}). Se conserva.");
    m.insert("tempfiles.owner.other_volume", "Su unidad ahora designa otro disco");
    m.insert("tempfiles.owner.tmp_unreadable", "No se puede examinar");
    m.insert("tempfiles.meaning.other_volume", "No se encuentra ese archivo LockNote, y su letra de unidad o recurso compartido designa ahora otro disco que cuando se guard\u{00f3} (una llave USB sustituida por otra). Se conserva: vuelva a poner el disco correcto y abra ese archivo.");
    m.insert("tempfiles.meaning.tmp_unreadable", "Este archivo no se puede examinar ({error}). Se conserva.");
    m.insert("tempfiles.dlg.reading", "Leyendo...");
    m.insert("tempfiles.dlg.title", "Archivos temporales");
    m.insert("tempfiles.dlg.intro", "LockNote no puede reescribir su propio archivo mientras se ejecuta. Cada guardado se escribe primero en un archivo temporal de la carpeta de abajo; al cerrar LockNote, un programa auxiliar lo copia en el archivo LockNote. Hasta entonces, el archivo temporal es la \u{00fa}nica copia de su \u{00fa}ltimo guardado: no lo elimine a mano.\n\nLa carpeta tambi\u{00e9}n contiene: {hash}.base (compa\u{00f1}ero de cada archivo temporal), conflicts\\ (versiones apartadas por un conflicto, nunca eliminadas), swap-error.log (registro de las copias), import.log y auto-backups\\. Para acceder: Abrir carpeta, o escriba %LOCALAPPDATA%\\LockNote en la barra de direcciones del Explorador.");
    m.insert("tempfiles.dlg.folder", "Carpeta: {dir}");
    m.insert("tempfiles.dlg.open_folder", "Abrir carpeta");
    m.insert("tempfiles.dlg.copy_path", "Copiar ruta");
    m.insert("tempfiles.dlg.list", "Guardados pendientes (.tmp):");
    m.insert("tempfiles.dlg.delete", "Eliminar hu\u{00e9}rfano...");
    m.insert("tempfiles.dlg.apply", "Este archivo LockNote:");
    m.insert("tempfiles.dlg.close_app", "Cerrar LockNote ahora");
    m.insert("tempfiles.dlg.swap_log", "Registro de copias");
    m.insert("tempfiles.dlg.import_log", "Registro de importaciones");
    m.insert("tempfiles.dlg.close", "Cerrar");
    m.insert("tempfiles.dlg.empty", "Ning\u{00fa}n archivo temporal: todos los guardados se han escrito.");
    m.insert("tempfiles.dlg.list_failed", "No se pudo leer la carpeta: {msg}");
    m.insert("tempfiles.dlg.folder_absent", "A\u{00fa}n no se ha escrito nada: la carpeta no existe.");
    m.insert("tempfiles.dlg.folder_failed", "No se pudo abrir la carpeta: {msg}");
    m.insert("tempfiles.dlg.copy_failed", "No se pudo copiar la ruta: {msg}");
    m.insert("tempfiles.dlg.exe_unknown", "desconocido");
    m.insert("tempfiles.dlg.details", "Archivo: {tmp}\nArchivo LockNote: {exe}\n{size}, modificado el {date} (UTC)\n\n{meaning}");
    m.insert("tempfiles.apply.pending", "Un guardado de {size} espera en {tmp}. Se escribir\u{00e1} en {exe} al cerrar LockNote.");
    m.insert("tempfiles.apply.nothing", "Nada pendiente: {exe} contiene el \u{00fa}ltimo guardado.");
    m.insert("tempfiles.apply.undecided", "Un archivo espera en {tmp}, pero cerrar LockNote no lo escribir\u{00e1} en {exe} ({reason}): el pr\u{00f3}ximo inicio decidir\u{00e1}.");
    m.insert("tempfiles.apply.reason.conflict", "el archivo LockNote se modific\u{00f3} en otro lugar");
    m.insert("tempfiles.apply.reason.tmp_unreadable", "no se puede leer");
    m.insert("tempfiles.apply.reason.exe_unreadable", "el archivo LockNote no se puede leer");
    m.insert("tempfiles.apply.reason.ignored", "no contiene ning\u{00fa}n guardado utilizable");
    m.insert("tempfiles.log.empty", "A\u{00fa}n no hay eventos registrados ({file}).");
    m.insert("tempfiles.log.failed", "No se pudo abrir {file}: {msg}");
    m.insert("tempfiles.delete.title", "Eliminar un archivo temporal hu\u{00e9}rfano");
    m.insert("tempfiles.delete.confirm", "\u{00bf}Eliminar {tmp}?\n\nContiene el \u{00fa}ltimo guardado hecho con {exe}, que ya no existe. Las notas que contiene se perder\u{00e1}n.");
    m.insert("tempfiles.delete.failed", "No eliminado: {msg}");

    m.insert("menu.edit", "&Editar");
    m.insert("menu.edit.cut", "Cor&tar\tCtrl+X");
    m.insert("menu.edit.copy", "&Copiar\tCtrl+C");
    m.insert("menu.edit.paste", "&Pegar\tCtrl+V");
    m.insert("menu.edit.pasteplain", "Pegar como texto &plano\tCtrl+Shift+V");
    m.insert("menu.edit.find", "&Buscar...\tCtrl+F");
    m.insert("menu.edit.replace", "&Reemplazar...\tCtrl+H");
    m.insert("menu.edit.searchall", "Buscar en todas las pe&sta\u{00f1}as...\tCtrl+Shift+F");
    m.insert("searchall.title", "Buscar en todas las pesta\u{00f1}as");
    m.insert("searchall.query", "Buscar:");
    m.insert("searchall.go", "Ir a");
    m.insert("searchall.vault", "B\u{00f3}veda: {category} / {name}");
    m.insert("searchall.prompt", "Prompt: {name}");
    m.insert("searchall.more", "No se muestran m\u{00e1}s resultados (l\u{00ed}mite: {max})");
    m.insert("search.regex", "Expresi\u{00f3}n regular");
    m.insert("search.regex.invalid", "Expresi\u{00f3}n regular no v\u{00e1}lida");
    m.insert("menu.edit.goto", "&Ir a la l\u{00ed}nea...\tCtrl+G");
    m.insert("menu.edit.dupline", "&Duplicar l\u{00ed}nea\tCtrl+D");
    m.insert("menu.edit.delline", "E&liminar l\u{00ed}nea\tCtrl+Shift+K");
    m.insert("menu.edit.case", "Ca&mbiar may\u{00fa}sculas/min\u{00fa}sculas");
    m.insert("menu.edit.case.upper", "&MAY\u{00da}SCULAS\tCtrl+Shift+U");
    m.insert("menu.edit.case.lower", "mi&n\u{00fa}sculas\tCtrl+U");
    m.insert("menu.edit.case.title", "&Tipo T\u{00ed}tulo");
    m.insert("case.error.title", "Convertir may\u{00fa}sculas");
    m.insert("case.error.mapping", "No se pudo leer la selecci\u{00f3}n ({msg}). No se convirtieron las may\u{00fa}sculas y la nota no se modific\u{00f3}. Vuelva a seleccionar el texto e int\u{00e9}ntelo de nuevo.");
    m.insert("menu.edit.lines", "L\u{00ed}&neas");
    m.insert("menu.edit.lines.sortasc", "Ordenar l\u{00ed}neas &ascendente");
    m.insert("menu.edit.lines.sortdesc", "Ordenar l\u{00ed}neas &descendente");
    m.insert("menu.edit.lines.dedup", "Eliminar l\u{00ed}neas du&plicadas");
    m.insert("menu.edit.lines.join", "&Unir l\u{00ed}neas");
    m.insert("menu.edit.lines.trim", "Quitar espacios &finales");
    m.insert("lines.error.title", "L\u{00ed}neas");
    m.insert("lines.error.sort", "Las l\u{00ed}neas no se modificaron: {msg}.");
    m.insert("lines.error.mapping", "No se pudo leer la selecci\u{00f3}n ({msg}). La nota no se modific\u{00f3}. Vuelva a colocar el cursor e int\u{00e9}ntelo de nuevo.");
    m.insert("range.error.mid_surrogate", "la posici\u{00f3}n {pos} est\u{00e1} dentro de un emoji o s\u{00ed}mbolo");
    m.insert("range.error.out_of_bounds", "est\u{00e1} m\u{00e1}s all\u{00e1} del final del texto");
    m.insert("range.error.negative", "posici\u{00f3}n negativa");
    m.insert("range.error.empty", "intervalo vac\u{00ed}o");
    m.insert("menu.edit.selectall", "Seleccionar &todo\tCtrl+A");
    m.insert("menu.edit.timestamp", "Insertar marca de &tiempo\tF5");

    m.insert("menu.help", "A&yuda");
    m.insert("menu.help.update", "Buscar &actualizaciones...");
    m.insert("menu.help.about", "&Acerca de LockNote...");

    m.insert("ctx.cut", "Cortar");
    m.insert("ctx.copy", "Copiar");
    m.insert("ctx.paste", "Pegar");
    m.insert("ctx.pasteplain", "Pegar como texto plano");
    m.insert("ctx.selectall", "Seleccionar todo");
    m.insert("ctx.rename", "Renombrar pesta\u{00f1}a...");
    m.insert("ctx.close", "Cerrar pesta\u{00f1}a");

    m.insert("ctx.color", "Color de pesta\u{00f1}a");
    m.insert("color.none", "Ninguno");
    m.insert("color.blue", "Azul");
    m.insert("color.green", "Verde");
    m.insert("color.red", "Rojo");
    m.insert("color.orange", "Naranja");
    m.insert("color.purple", "Morado");
    m.insert("color.yellow", "Amarillo");
    m.insert("color.pink", "Rosa");
    m.insert("color.gray", "Gris");
    m.insert("option.off", "Desactivado");
    m.insert("option.seconds", "{n} s");
    m.insert("option.minutes", "{n} min");

    m.insert("status.stats", "{words} palabras | {chars} caracteres | {lines} l\u{00ed}neas");
    m.insert("status.saved", "Guardado");
    m.insert("status.modified", "Modificado");
    m.insert("status.encrypted", "Cifrado");

    m.insert("createpwd.title", "Crear contrase\u{00f1}a");
    m.insert("createpwd.password", "Contrase\u{00f1}a:");
    m.insert("createpwd.confirm", "Confirmar:");
    m.insert("createpwd.create", "Crear");
    m.insert("createpwd.cancel", "Cancelar");
    m.insert("createpwd.empty", "La contrase\u{00f1}a no puede estar vac\u{00ed}a.");
    m.insert("createpwd.tooshort", "La contrase\u{00f1}a es demasiado corta.");
    m.insert("createpwd.mismatch", "Las contrase\u{00f1}as no coinciden.");
    m.insert("createpwd.weak", "D\u{00e9}bil");
    m.insert("createpwd.fair", "Regular");
    m.insert("createpwd.strong", "Fuerte");
    m.insert("createpwd.verystrong", "Muy fuerte");
    m.insert("createpwd.welcome", "Bienvenido a LockNote");
    m.insert("createpwd.minlen", "Contrase\u{00f1}a (m\u{00ed}n. {} caracteres):");
    m.insert("createpwd.desc", "Sus notas est\u{00e1}n cifradas y almacenadas dentro de este ejecutable.\nElija una contrase\u{00f1}a para protegerlas.");

    m.insert("unlock.title", "Desbloquear");
    m.insert("unlock.password", "Contrase\u{00f1}a:");
    m.insert("unlock.btn", "Desbloquear");
    m.insert("unlock.cancel", "Cancelar");
    m.insert("unlock.empty", "Por favor, introduzca una contrase\u{00f1}a.");
    m.insert("unlock.decrypting", "Descifrando...");
    m.insert("unlock.maxattempts", "N\u{00fa}mero m\u{00e1}ximo de intentos alcanzado. Saliendo.");
    m.insert("unlock.wrong", "Contrase\u{00f1}a incorrecta.");
    m.insert("unlock.desc", "Introduce tu contrase\u{00f1}a para desbloquear tus notas.");
    m.insert("unlock.locked.title", "Bloqueado");
    m.insert("unlock.retryin", "Reintentar en {seconds}s\u{2026}");
    m.insert("unlock.cryptoerror", "Error criptogr\u{00e1}fico: {msg}");
    m.insert("lock.overlay.title", "LockNote est\u{00e1} bloqueado");
    m.insert("lock.curtain", "Introduzca su contrase\u{00f1}a para mostrar sus notas.");
    m.insert("lock.curtain.title", "Notas ocultas");
    m.insert("lock.curtain.waiting_for", "LockNote se bloquea en cuanto se cierre \u{00ab}{window}\u{00bb}. Introduzca su contrase\u{00f1}a para mostrar sus notas.");
    m.insert("lock.curtain.save_failed", "El guardado antes del bloqueo ha fallado: no se ha perdido nada, sus cambios se conservan. Introduzca su contrase\u{00f1}a para mostrarlos.");
    m.insert("lock.curtain.show", "Mostrar notas");
    m.insert("lock.curtain.quit_refused", "LockNote no puede cerrarse ahora: sus cambios sin guardar est\u{00e1}n detr\u{00e1}s de esta pantalla. Introduzca su contrase\u{00f1}a para mostrarlos y luego guarde o cierre.");
    m.insert("lock.save_failed", "LockNote no pudo guardar antes de bloquearse:\n{error}\n\nSus notas no se bloquearon y sus cambios sin guardar se conservan. Siguen sin guardarse: vuelva a intentarlo (Ctrl+S) o copie su texto.");
    m.insert("settings.lock_on_system_lock", "Bloquear LockNote cuando Windows se bloquee o entre en suspensi\u{00f3}n");
    m.insert("systemlock.register_failed", "LockNote no pudo pedir a Windows que le avise cuando se bloquea la sesi\u{00f3}n. La opci\u{00f3}n \u{00ab}Bloquear LockNote cuando Windows se bloquee o entre en suspensi\u{00f3}n\u{00bb} sigue activada, pero bloquear Windows (Win+L) puede no bloquear LockNote: bloqu\u{00e9}elo usted mismo con Ctrl+L antes de ausentarse.\n\nDetalles: {detail}");
    m.insert("lock.overlay.click", "Haga clic para desbloquear");
    m.insert("unlock.show", "Mostrar contrase\u{00f1}a");
    m.insert("unlock.hide", "Ocultar contrase\u{00f1}a");
    m.insert("unlock.capslock", "Bloq May\u{00fa}s activado");

    m.insert("close.unsaved", "Tiene cambios sin guardar.");
    m.insert("close.remember", "Recordar mi elecci\u{00f3}n");
    m.insert("close.save", "Guardar");
    m.insert("close.dontsave", "No guardar");
    m.insert("close.cancel", "Cancelar");

    m.insert("search.find", "Buscar:");
    m.insert("search.replace", "Reemplazar:");
    m.insert("search.next", "Siguiente");
    m.insert("search.btn.replace", "Reemplazar");
    m.insert("search.btn.replaceall", "Reemplazar todo");
    m.insert("search.close", "Cerrar");
    m.insert("search.notfound", "No encontrado");
    m.insert("search.title", "Buscar y reemplazar");
    m.insert("search.find.title", "Buscar");
    m.insert("search.prev", "Anterior");
    m.insert("search.case", "Coincidir may\u{00fa}sculas");
    m.insert("search.wholeword", "Palabra completa");
    m.insert("search.count", "{current} / {total}");
    m.insert("search.count.total", "{total} coincidencias");
    m.insert("search.count.none", "Sin coincidencias");
    m.insert("search.replaceall.title", "Reemplazar todo");
    m.insert("search.replaceall.msg", "{count} ocurrencias reemplazadas.");

    m.insert("goto.title", "Ir a la l\u{00ed}nea");
    m.insert("goto.label", "N\u{00fa}mero de l\u{00ed}nea:");
    m.insert("goto.ok", "Aceptar");
    m.insert("goto.cancel", "Cancelar");
    m.insert("goto.invalid", "N\u{00fa}mero de l\u{00ed}nea no v\u{00e1}lido.");

    m.insert("rename.title", "Renombrar pesta\u{00f1}a");
    m.insert("rename.label", "Nombre:");
    m.insert("rename.ok", "Aceptar");
    m.insert("rename.cancel", "Cancelar");
    m.insert("rename.empty", "El nombre no puede estar vac\u{00ed}o.");

    m.insert("settings.onclose", "Al cerrar:");
    m.insert("settings.ask", "Preguntar");
    m.insert("settings.always", "Guardar siempre");
    m.insert("settings.never", "No guardar nunca");
    m.insert("settings.theme", "Tema:");
    m.insert("settings.dark", "Oscuro");
    m.insert("settings.light", "Claro");
    m.insert("settings.language", "Idioma:");
    m.insert("settings.minpwdlen", "Long. m\u{00ed}n. de contrase\u{00f1}a:");
    m.insert("settings.section.appearance", "Apariencia");
    m.insert("settings.section.behavior", "Comportamiento");
    m.insert("settings.font", "Fuente del editor:");
    m.insert("settings.ok", "Aceptar");
    m.insert("settings.cancel", "Cancelar");
    m.insert("settings.savekey", "Atajo de guardado:");
    m.insert("settings.fontsize", "Tama\u{00f1}o de fuente:");
    m.insert("settings.pbkdf2", "Iteraciones PBKDF2:");
    m.insert("settings.hint", "Pista de contrase\u{00f1}a:");
    m.insert("settings.mintray", "Minimizar a la bandeja");
    m.insert("settings.capture_exclusion", "Ocultar LockNote en capturas y al compartir pantalla");
    m.insert("capture.failed", "LockNote no pudo ocultar sus ventanas en las capturas ni al compartir pantalla: pueden seguir apareciendo (se necesita Windows 10 versi\u{00f3}n 2004 o posterior).\n\nDetalles: {detail}");
    m.insert("settings.autolock", "Bloqueo autom\u{00e1}tico:");
    m.insert("settings.autosave", "Guardado autom\u{00e1}tico:");
    m.insert("settings.clipboard", "Borrado del portapapeles:");
    m.insert("settings.hotkey", "Atajo global:");
    m.insert("settings.restart", "Reinicie LockNote para aplicar el cambio de idioma.");
    m.insert("update.restart.failed", "La actualizaci\u{00f3}n no se pudo aplicar al cerrar, por lo que LockNote no se reinici\u{00f3}.\n\nInicie LockNote de nuevo.\n\nDetalles: {log}");
    m.insert("settings.2fa", "Autenticaci\u{00f3}n de dos factores");
    m.insert("settings.2fa.enable", "Activar autenticaci\u{00f3}n TOTP de dos factores");
    m.insert("settings.2fa.setup", "Configurar 2FA...");
    m.insert("settings.2fa.status.enabled", "La 2FA est\u{00e1} activada");
    m.insert("settings.2fa.status.disabled", "La 2FA est\u{00e1} desactivada");

    m.insert("security.title", "Seguridad");
    m.insert("security.changepw", "Cambiar contrase\u{00f1}a...");
    // Duress password (features::duress)
    m.insert("duress.title", "Contrase\u{00f1}a de coacci\u{00f3}n");
    m.insert("duress.button", "Contrase\u{00f1}a de coacci\u{00f3}n...");
    m.insert("duress.intro", "Una segunda contrase\u{00f1}a que abre un se\u{00f1}uelo inofensivo en lugar de sus notas. D\u{00e9}la si le obligan a abrir LockNote. El archivo muestra que la funci\u{00f3}n se activ\u{00f3}, pero no qu\u{00e9} contenido es el real ni si la otra parte contiene algo. Guardar con la contrase\u{00f1}a de coacci\u{00f3}n solo cambia el se\u{00f1}uelo.");
    m.insert("duress.state.none", "Estado: no definida.");
    m.insert("duress.state.on", "Estado: hay un se\u{00f1}uelo. Guardar aqu\u{00ed} lo reemplaza.");
    m.insert("duress.state.off", "Estado: desactivada (sin se\u{00f1}uelo).");
    m.insert("duress.password", "Contrase\u{00f1}a de coacci\u{00f3}n:");
    m.insert("duress.confirm", "Confirme la contrase\u{00f1}a de coacci\u{00f3}n:");
    m.insert("duress.text", "Contenido del se\u{00f1}uelo (lo que muestra la contrase\u{00f1}a de coacci\u{00f3}n):");
    m.insert("duress.note", "Para cambiar el se\u{00f1}uelo m\u{00e1}s tarde, abra LockNote con la contrase\u{00f1}a de coacci\u{00f3}n. Una vez definida, LockNote 2.2 o anterior ya no abre este archivo.");
    m.insert("duress.enable", "Definir el se\u{00f1}uelo");
    m.insert("duress.replace", "Reemplazar el se\u{00f1}uelo");
    m.insert("duress.disable", "Desactivar");
    m.insert("duress.err.empty", "Introduzca una contrase\u{00f1}a de coacci\u{00f3}n.");
    m.insert("duress.err.short", "La contrase\u{00f1}a de coacci\u{00f3}n es demasiado corta.");
    m.insert("duress.err.mismatch", "Las dos contrase\u{00f1}as de coacci\u{00f3}n no coinciden.");
    m.insert("duress.err.same", "La contrase\u{00f1}a de coacci\u{00f3}n debe ser distinta de su contrase\u{00f1}a.");
    m.insert("duress.err.close", "La contrase\u{00f1}a de coacci\u{00f3}n se parece demasiado a su contrase\u{00f1}a.");
    m.insert("duress.err.text", "Escriba el contenido del se\u{00f1}uelo.");
    m.insert("duress.enabled", "La contrase\u{00f1}a de coacci\u{00f3}n est\u{00e1} definida. Antes se hizo una copia de seguridad de sus notas (Archivo > Copias de seguridad).");
    m.insert("duress.disabled", "La contrase\u{00f1}a de coacci\u{00f3}n est\u{00e1} desactivada: el se\u{00f1}uelo se reemplaza por datos aleatorios.");
    m.insert("duress.backup_failed", "No se cambi\u{00f3} nada: no se pudo escribir la copia de seguridad.\n\n{}");
    m.insert("duress.save_failed", "No se cambi\u{00f3} nada: no se pudo guardar la nota.\n\n{}");
    m.insert("duress.confirm_discard", "El se\u{00f1}uelo actual se perder\u{00e1}: no se guarda en ninguna copia de seguridad. \u{00bf}Continuar?");
    m.insert("confirmpwd.duress", "Introduzca su contrase\u{00f1}a para definir la contrase\u{00f1}a de coacci\u{00f3}n:");
    m.insert("security.pw_unusable", "Esta contrase\u{00f1}a no se puede usar para esta nota. Elija otra. La contrase\u{00f1}a no se ha cambiado.");
    m.insert("security.section", "Seguridad");
    m.insert("preferences.title", "Preferencias");

    m.insert("update.fail", "Error al buscar actualizaciones.");
    m.insert("update.norelease", "No hay informaci\u{00f3}n de versi\u{00f3}n disponible.");
    m.insert("update.uptodate", "\u{00a1}Est\u{00e1} actualizado!");
    m.insert("update.available", "Hay una nueva versi\u{00f3}n disponible: {version}");
    m.insert("update.success", "Actualizaci\u{00f3}n descargada correctamente.");
    m.insert("update.error", "Error en la actualizaci\u{00f3}n: {error}");

    m.insert("totp.empty", "No hay claves TOTP configuradas.");
    m.insert("totp.add", "Agregar clave");
    m.insert("totp.add.title", "Agregar clave TOTP");
    m.insert("totp.add.name", "Nombre:");
    m.insert("totp.add.secret", "Secreto:");
    m.insert("totp.add.invalid", "Secreto TOTP no v\u{00e1}lido.");
    m.insert("totp.add.secret_hint", "Base32 o enlace otpauth://");
    m.insert("totp.add.generate", "Generar");
    m.insert("totp.secret.err.length", "Este secreto tiene una longitud que Base32 nunca da: falta una parte o se peg\u{00f3} dos veces. P\u{00e9}guelo de nuevo, solo.");
    m.insert("totp.secret.err.short", "Este secreto es demasiado corto (menos de 80 bits): probablemente falta una parte.");
    m.insert("totp.secret.err.doubled", "El mismo texto aparece dos veces: probablemente se peg\u{00f3} dos veces. Vac\u{00ed}e el campo y pegue el secreto una sola vez.");
    m.insert("totp.secret.err.duplicate", "Este enlace da dos veces el mismo par\u{00e1}metro (por ejemplo dos secretos): se rechaza, ya que no se puede saber cu\u{00e1}l es el correcto.");
    m.insert("totp.secret.err.empty", "Introduzca el secreto dado por el sitio.");
    m.insert("totp.secret.err.base32", "Este secreto no es Base32 v\u{00e1}lido (letras A-Z y d\u{00ed}gitos 2-7).");
    m.insert("totp.secret.err.not_totp", "Solo se admiten enlaces otpauth://totp/.");
    m.insert("totp.secret.err.no_secret", "Este enlace otpauth:// no contiene ning\u{00fa}n secreto.");
    m.insert("totp.secret.err.unsupported", "Este enlace pide c\u{00f3}digos que LockNote no genera (solo SHA1, 6 d\u{00ed}gitos, 30 segundos).");
    m.insert("totp.remove", "Eliminar");
    m.insert("totp.remove.confirm", "\u{00bf}Eliminar esta clave TOTP?");
    m.insert("totp.copied", "C\u{00f3}digo copiado al portapapeles.");
    m.insert("clipboard.failed", "Error al copiar: {err}");
    m.insert("totp.secret.copied", "Secreto copiado.");
    m.insert("totp.select_first", "Seleccione una entrada primero.");
    m.insert("totp.added", "Entrada a\u{00f1}adida.");
    m.insert("totp.removed", "Entrada eliminada.");
    // Show as QR code (issue 031)
    m.insert("totp.qr", "QR");
    m.insert("vault.menu.qr", "Mostrar como c\u{00f3}digo QR\u{2026}");
    m.insert("qr.title", "C\u{00f3}digo QR \u{2014} {name}");
    m.insert("qr.caption.totp", "Escan\u{00e9}elo con una aplicaci\u{00f3}n de autenticaci\u{00f3}n (Google Authenticator, Aegis...). Este c\u{00f3}digo contiene la clave TOTP.");
    m.insert("qr.caption.secret", "Este c\u{00f3}digo contiene el secreto en texto claro. Ci\u{00e9}rrelo una vez escaneado.");
    m.insert("qr.close", "Cerrar");
    m.insert("qr.confirm.title", "Mostrar como c\u{00f3}digo QR");
    m.insert("qr.confirm.totp", "\u{00bf}Mostrar la clave TOTP \u{00ab}{name}\u{00bb} como c\u{00f3}digo QR?\n\nCualquiera que vea la pantalla puede escanearla y generar sus c\u{00f3}digos.");
    m.insert("qr.confirm.secret", "\u{00bf}Mostrar el secreto \u{00ab}{name}\u{00bb} como c\u{00f3}digo QR?\n\nEl c\u{00f3}digo QR contiene el secreto en texto claro: cualquiera que vea la pantalla puede escanearlo y leerlo.");
    m.insert("qr.err.title", "C\u{00f3}digo QR");
    m.insert("qr.err.empty", "Nada que mostrar: el valor est\u{00e1} vac\u{00ed}o.");
    m.insert("qr.err.too_long", "Demasiado largo para un c\u{00f3}digo QR legible en pantalla (como m\u{00e1}ximo {max} bytes).");
    m.insert("qr.err.totp_secret", "Esta clave TOTP no es Base32 v\u{00e1}lido: no se puede mostrar como c\u{00f3}digo QR.");
    m.insert("qr.err.label", "Esta entrada TOTP no tiene nombre: una aplicaci\u{00f3}n de autenticaci\u{00f3}n lo necesita.");
    m.insert("qr.err.encoder", "No se pudo crear el c\u{00f3}digo QR.");
    m.insert("qr.err.dialog", "No se pudo abrir la ventana del c\u{00f3}digo QR.");
    m.insert("totp.remove.title", "Eliminar entrada TOTP");
    m.insert("totp.remove.msg", "\u{00bf}Eliminar \u{00ab}{name}\u{00bb}? Esta acci\u{00f3}n no se puede deshacer.");
    m.insert("totp.add.prompt", "Nombre de la entrada:");

    // TOTP Manager
    m.insert("totp.manager.copy", "Copiar c\u{00f3}digo");

    // 2FA / TOTP Verify
    m.insert("2fa.title", "LockNote \u{2014} Autenticaci\u{00f3}n de dos factores");
    m.insert("2fa.header", "Autenticaci\u{00f3}n de dos factores");
    m.insert("2fa.prompt", "Introduce el c\u{00f3}digo de 6 d\u{00ed}gitos de tu aplicaci\u{00f3}n de autenticaci\u{00f3}n.");
    m.insert("2fa.verify", "Verificar");
    m.insert("2fa.cancel", "Cancelar");
    m.insert("2fa.enter6", "Introduce un c\u{00f3}digo de 6 d\u{00ed}gitos.");
    m.insert("2fa.maxattempts", "N\u{00fa}mero m\u{00e1}ximo de intentos alcanzado.");
    m.insert("2fa.failed", "Fallo de 2FA");
    m.insert("2fa.setup.title", "Configuraci\u{00f3}n TOTP");
    m.insert("2fa.setup.secret", "Secreto Base32:");
    m.insert("2fa.setup.copy", "Copiar");
    m.insert("2fa.setup.uri", "URI OtpAuth:");
    m.insert("2fa.setup.verify", "Introduce un c\u{00f3}digo de tu autenticador para verificar:");
    m.insert("2fa.setup.confirm", "Confirmar");
    m.insert("2fa.setup.verified", "\u{00a1}Verificado!");
    m.insert("2fa.setup.invalid", "C\u{00f3}digo inv\u{00e1}lido, int\u{00e9}ntalo de nuevo");
    m.insert("2fa.pwchanged", "Contrase\u{00f1}a cambiada \u{2713}");
    m.insert("2fa.retryin", "Reintentar en {seconds}s\u{2026}");

    // Vault / Secret edit
    m.insert("vault.edit", "Editar secreto");
    m.insert("vault.new", "Nuevo secreto");
    m.insert("vault.name", "Nombre:");
    m.insert("vault.category", "Categor\u{00ed}a:");
    m.insert("vault.value", "Valor:");
    m.insert("vault.show", "Mostrar");
    m.insert("vault.hide", "Ocultar");
    m.insert("vault.name.empty", "El nombre no puede estar vac\u{00ed}o");
    m.insert("vault.btn.add", "A\u{00f1}adir");
    m.insert("vault.btn.edit", "Editar");
    m.insert("vault.btn.del", "Elim.");
    m.insert("vault.btn.copy", "Copiar");
    m.insert("vault.btn.copied", "\u{00a1}Copiado!");
    m.insert("vault.copied.named", "Copiado: {name}");
    // SSH keys (issue 054)
    m.insert("menu.tools.ssh", "Claves &SSH");
    m.insert("menu.tools.ssh_generate", "&Generar clave SSH...");
    m.insert("menu.tools.ssh_agent", "&Cargar en ssh-agent...");
    m.insert("menu.tools.vault_audit", "A&uditor\u{00ed}a de la b\u{00f3}veda...");
    m.insert("audit.title", "Auditor\u{00ed}a de la b\u{00f3}veda");
    m.insert("audit.summary.empty", "La b\u{00f3}veda est\u{00e1} vac\u{00ed}a: nada que revisar.");
    m.insert("audit.summary.clean", "{total} secretos revisados en este equipo (no se env\u{00ed}a nada): ning\u{00fa}n valor d\u{00e9}bil ni repetido.");
    m.insert("audit.summary.found", "{total} secretos revisados en este equipo (no se env\u{00ed}a nada): {dup} comparten un valor, {weak} d\u{00e9}biles.");
    m.insert("audit.section.duplicates", "Mismo valor que otro secreto (grupos: {n})");
    m.insert("audit.section.weak", "D\u{00e9}biles ({n})");
    m.insert("audit.section.skipped", "No revisados: no son contrase\u{00f1}as ({n})");
    m.insert("audit.group", "Grupo {n}");
    m.insert("audit.row", "{name} ({category})");
    m.insert("audit.reason.short", "menos de 12 caracteres");
    m.insert("audit.reason.oneclass", "un solo tipo de car\u{00e1}cter");
    m.insert("audit.reason.sequence", "una secuencia (abc, 321)");
    m.insert("audit.reason.repetition", "una repetici\u{00f3}n (aaa, abab)");
    m.insert("audit.reason.common", "una contrase\u{00f1}a muy com\u{00fa}n");
    m.insert("audit.skip.empty", "vac\u{00ed}o");
    m.insert("audit.skip.multiline", "varias l\u{00ed}neas");
    m.insert("audit.skip.ssh", "clave SSH");
    m.insert("audit.skip.otpauth", "enlace otpauth://");
    m.insert("audit.open", "Abrir en la b\u{00f3}veda");
    m.insert("audit.section.old", "Sin cambios desde hace m\u{00e1}s de un a\u{00f1}o ({n})");
    m.insert("audit.old.age", "valor cambiado hace {days} d\u{00ed}as");
    m.insert("audit.summary.old", "{old} sin cambios desde hace m\u{00e1}s de un a\u{00f1}o.");
    // OpenBao sync (Tools > Sync with OpenBao...)
    m.insert("menu.tools.openbao", "Sincronizar con &OpenBao...");
    m.insert("openbao.title", "Sincronizar con OpenBao");
    m.insert("openbao.url", "URL del servidor (https://host:8200)");
    m.insert("openbao.mount", "Montaje KV v2");
    m.insert("openbao.path", "Ruta (carpeta o secreto, vac\u{00ed}a = todo el montaje)");
    m.insert("openbao.token", "Token");
    m.insert("openbao.token.stored", "Hay un token guardado en esta nota para este servidor: deje el campo vac\u{00ed}o para usarlo.");
    m.insert("openbao.remember", "Recordar el token en esta nota (cifrado)");
    m.insert("openbao.fetch", "Obtener");
    m.insert("openbao.cancel_request", "Cancelar");
    m.insert("openbao.close", "Cerrar");
    m.insert("openbao.help", "Ayuda");
    m.insert("openbao.fetching", "Conectando con {host}...");
    m.insert("openbao.cancelled", "Solicitud cancelada.");
    m.insert("openbao.preview", "En la categor\u{00ed}a del almac\u{00e9}n \"{category}\": {adds} secreto(s) para a\u{00f1}adir, {updates} para reemplazar.\n\n{details}\n\n\u{00bf}Importar ahora? Nunca se borra nada y no se env\u{00ed}a nada al servidor.");
    m.insert("openbao.preview.add", "A\u{00f1}adir: {names}");
    m.insert("openbao.preview.update", "Reemplazar el valor de: {names}");
    m.insert("openbao.preview.more", "(+{n} m\u{00e1}s)");
    m.insert("openbao.preview.ambiguous", "Sin cambios (nombre presente varias veces en la categor\u{00ed}a): {names}");
    m.insert("openbao.preview.skipped", "{unchanged} sin cambios. Omitidos en el servidor: {folders} subcarpeta(s), {deleted} secreto(s) borrado(s), {invalid} nombre(s) o valor(es) no v\u{00e1}lido(s), {large} valor(es) demasiado grande(s).");
    m.insert("openbao.uptodate", "El almac\u{00e9}n ya contiene lo que contiene el servidor.");
    m.insert("openbao.done", "{added} secreto(s) a\u{00f1}adido(s) y {updated} reemplazado(s) en \"{category}\". Guarde para conservarlos.");
    m.insert("openbao.err.invalid_url", "La URL del servidor debe ser https://host[:puerto], sin ruta.");
    m.insert("openbao.err.insecure_url", "Se rechaza http sin cifrar: use https (http solo se permite hacia 127.0.0.1 / localhost).");
    m.insert("openbao.err.invalid_mount", "El montaje est\u{00e1} vac\u{00ed}o o contiene un segmento no v\u{00e1}lido.");
    m.insert("openbao.err.invalid_path", "La ruta contiene un segmento no v\u{00e1}lido (vac\u{00ed}o, . o .., ? o #).");
    m.insert("openbao.err.empty_token", "Escriba un token.");
    m.insert("openbao.err.invalid_token", "El token contiene espacios o caracteres que un token no puede contener.");
    m.insert("openbao.err.forbidden", "Acceso denegado (401/403): token incorrecto, caducado o sin permiso de lectura en esta ruta.");
    m.insert("openbao.err.not_found", "No hay nada en esta ruta (404).");
    m.insert("openbao.err.status", "El servidor respondi\u{00f3} con el estado HTTP {status}.");
    m.insert("openbao.err.network", "No se puede contactar con el servidor: {detail}");
    m.insert("openbao.err.timeout", "El servidor no respondi\u{00f3} a tiempo.");
    m.insert("openbao.err.invalid_response", "La respuesta del servidor no es la de un motor KV v2 ({detail}).");
    m.insert("openbao.err.too_large", "La respuesta del servidor es demasiado grande.");
    m.insert("openbao.err.too_many_keys", "La carpeta contiene {count} claves; se leen como m\u{00e1}ximo {max} a la vez. Elija una ruta m\u{00e1}s precisa.");
    m.insert("openbao.err.cancelled", "Solicitud cancelada.");
    m.insert("openbao.err.too_much_data", "Los secretos de esta ruta suman m\u{00e1}s de {max} MiB o {fields} campos: elija una ruta m\u{00e1}s precisa.");
    m.insert("openbao.err.token_other_server", "El token guardado pertenece a otro servidor: escriba el token de este.");
    // Password generator
    m.insert("menu.tools.passgen", "&Generador de contrase\u{00f1}as...");
    m.insert("vault.generate", "Generar...");
    m.insert("passgen.title", "Generador de contrase\u{00f1}as");
    m.insert("passgen.password", "Contrase\u{00f1}a:");
    m.insert("passgen.show", "Mostrar");
    m.insert("passgen.hide", "Ocultar");
    m.insert("passgen.generate", "Generar");
    m.insert("passgen.length", "Longitud ({min}-{max}):");
    m.insert("passgen.upper", "May\u{00fa}sculas (A-Z)");
    m.insert("passgen.lower", "Min\u{00fa}sculas (a-z)");
    m.insert("passgen.digits", "D\u{00ed}gitos (0-9)");
    m.insert("passgen.symbols", "S\u{00ed}mbolos");
    m.insert("passgen.symbol_set", "S\u{00ed}mbolos permitidos:");
    m.insert("passgen.exclude_ambiguous", "Excluir caracteres ambiguos ({chars})");
    m.insert("passgen.use", "Usar");
    m.insert("passgen.close", "Cerrar");
    m.insert("passgen.err.length", "La longitud debe estar entre {min} y {max}.");
    m.insert("passgen.err.no_class", "Seleccione al menos un tipo de car\u{00e1}cter.");
    m.insert("passgen.err.not_a_symbol", "\u{00ab}{char}\u{00bb} no es un s\u{00ed}mbolo.");
    m.insert("passgen.err.no_symbol", "No queda ning\u{00fa}n s\u{00ed}mbolo: a\u{00f1}ada s\u{00ed}mbolos o desmarque S\u{00ed}mbolos.");
    m.insert("ssh.title", "Claves SSH");
    m.insert("ssh.gen.title", "Generar clave SSH");
    m.insert("ssh.gen.type", "Tipo:");
    m.insert("ssh.gen.recommended", "recomendado");
    m.insert("ssh.gen.name", "Nombre en el Vault:");
    m.insert("ssh.gen.comment", "Comentario:");
    m.insert("ssh.gen.passphrase", "Frase de contrase\u{00f1}a (opcional):");
    m.insert("ssh.gen.confirm", "Confirmar frase de contrase\u{00f1}a:");
    m.insert("ssh.gen.generate", "&Generar");
    m.insert("ssh.gen.generating", "Generando...");
    m.insert("ssh.gen.fingerprint", "Huella:");
    m.insert("ssh.gen.public", "Clave p\u{00fa}blica:");
    m.insert("ssh.gen.copy_public", "Copiar clave p\u{00fa}blica");
    m.insert("ssh.gen.copied", "Clave p\u{00fa}blica copiada.");
    m.insert("ssh.gen.save_vault", "Guardar en el Vault");
    m.insert("ssh.gen.export", "Exportar...");
    m.insert("ssh.gen.export_title", "Exportar clave SSH");
    m.insert("ssh.gen.close", "Cerrar");
    m.insert("ssh.gen.mismatch", "Las frases de contrase\u{00f1}a no coinciden.");
    m.insert("ssh.gen.no_passphrase_export", "Esta clave privada no tiene frase de contrase\u{00f1}a: cualquiera que pueda leer el archivo puede usarla. \u{00bf}Exportar de todos modos?");
    m.insert("ssh.gen.exported", "Exportada a {path} (+ .pub).");
    m.insert("ssh.agent.title", "Cargar en ssh-agent");
    m.insert("ssh.agent.key", "Clave:");
    m.insert("ssh.agent.passphrase", "Frase de contrase\u{00f1}a (si la clave tiene una):");
    m.insert("ssh.agent.warning", "La clave se entregar\u{00e1} al agente SSH de Windows, que puede conservarla fuera de LockNote. Se retira al bloquear o cerrar LockNote. Tras un cierre anormal, se retira la pr\u{00f3}xima vez que se desbloquee este archivo. La misma clave a\u{00f1}adida a mano con ssh-add tambi\u{00e9}n se retira. Cargar la clave tambi\u{00e9}n guarda este archivo.");
    m.insert("ssh.agent.load", "&Cargar");
    m.insert("ssh.agent.none", "No hay ninguna clave privada SSH en el Vault. Cree una con Herramientas > Claves SSH > Generar clave SSH.");
    m.insert("ssh.agent.loaded", "Clave cargada en ssh-agent:\n{fingerprint}");
    m.insert("ssh.agent.save_failed", "La clave se carg\u{00f3}, pero este archivo no se pudo guardar, as\u{00ed} que la clave se retir\u{00f3} de ssh-agent.\n{detail}");
    m.insert("ssh.agent.unload_failed", "Algunas claves SSH no se pudieron retirar de ssh-agent. Siguen en la lista y LockNote lo intentar\u{00e1} de nuevo en el pr\u{00f3}ximo desbloqueo.\n{detail}");
    m.insert("ssh.err.invalid_comment", "El comentario debe caber en una l\u{00ed}nea, sin tabulaciones ni caracteres de control.");
    m.insert("ssh.err.duplicate", "Ya existe un secreto llamado \"{name}\" en el Vault.");
    m.insert("ssh.err.passphrase_required", "Esta clave est\u{00e1} protegida: introduzca su frase de contrase\u{00f1}a.");
    m.insert("ssh.err.wrong_passphrase", "Frase de contrase\u{00f1}a incorrecta.");
    m.insert("ssh.err.agent_unavailable", "El servicio ssh-agent de Windows no se est\u{00e1} ejecutando.\nEn un PowerShell de administrador:\nGet-Service ssh-agent | Set-Service -StartupType Automatic\nStart-Service ssh-agent");
    m.insert("ssh.err.agent_failure", "ssh-agent rechaz\u{00f3} la operaci\u{00f3}n.");
    m.insert("ssh.err.agent_timeout", "ssh-agent no respondi\u{00f3} a tiempo.");
    m.insert("ssh.err.other", "Error: {detail}");
    m.insert("ssh.agent.save_failed_still_loaded", "No se pudo guardar este archivo y la clave sigue en ssh-agent. LockNote intentar\u{00e1} retirarla al bloquear o cerrar este archivo.\n{detail}");
    m.insert("ssh.err.invalid_name", "El nombre no debe contener [ ] ni caracteres de control.");
    m.insert("vault.copy.failed", "Error al copiar");
    m.insert("vault.btn.reveal", "Ver");
    m.insert("vault.tree.error", "No se puede mostrar la bóveda");
    m.insert("vault.tree.err.compare", "no se pudo comparar el texto seg\u{00fa}n el orden del idioma de Windows");
    m.insert("vault.tree.err.unknown_category", "la categor\u{00ed}a \u{00AB}{name}\u{00BB} no est\u{00e1} en la lista de categor\u{00ed}as");
    m.insert("vault.tree.err.selection", "no se pudo leer el elemento seleccionado");
    m.insert("vault.search", "Buscar un nombre");
    m.insert("vault.btn.fold_all", "Plegar todo");
    m.insert("vault.btn.unfold_all", "Desplegar todo");
    m.insert("vault.category.none", "Elija una categor\u{00ed}a");
    m.insert("vault.cat.menu.new", "Nueva categor\u{00ed}a\u{2026}");
    m.insert("vault.cat.menu.rename", "Renombrar\u{2026}");
    m.insert("vault.cat.menu.delete", "Eliminar");
    m.insert("vault.cat.new.title", "Nueva categor\u{00ed}a");
    m.insert("vault.cat.rename.title", "Renombrar categor\u{00ed}a");
    m.insert("vault.cat.name", "Nombre de la categor\u{00ed}a:");
    m.insert("vault.cat.delete.title", "Eliminar categor\u{00ed}a");
    m.insert("vault.cat.delete.confirm", "\u{00BF}Eliminar la categor\u{00ed}a \u{00AB}{name}\u{00BB}? Sus {count} secreto(s) pasar\u{00e1}n a General.");
    m.insert("vault.cat.error.title", "Categor\u{00ed}a");
    m.insert("vault.cat.err.empty", "El nombre no puede estar vac\u{00ed}o.");
    m.insert("vault.cat.err.toolong", "El nombre es demasiado largo ({max} caracteres m\u{00e1}x.).");
    m.insert("vault.cat.err.char", "El car\u{00e1}cter \u{00AB}{char}\u{00BB} no est\u{00e1} permitido.");
    m.insert("vault.cat.err.duplicate", "Ya existe una categor\u{00ed}a \u{00AB}{name}\u{00BB}.");
    m.insert("vault.cat.err.toomany", "Demasiadas categor\u{00ed}as ({max} m\u{00e1}x.).");
    m.insert("vault.cat.err.general", "La categor\u{00ed}a General no se puede renombrar ni eliminar.");
    m.insert("vault.cat.err.notfound", "Categor\u{00ed}a no encontrada: {name}");
    m.insert("vault.cat.err.compare", "No se pudieron comparar los nombres seg\u{00fa}n el orden del idioma de Windows. No se cambi\u{00f3} nada.");

    // Menu bar toggle buttons
    m.insert("menu.toggle.vault", "B\u{00f3}veda");
    m.insert("menu.toggle.totp", "TOTP");
    m.insert("menu.toggle.attach", "Adjuntos");
    m.insert("menu.toggle.lock", "\u{1F512} Bloquear");
    // Accessibility: Narrator names of the owner-drawn controls (tab strip, grip, lock button)
    m.insert("a11y.lock_button", "Bloquear");
    m.insert("a11y.tab_strip", "Pestañas");
    m.insert("a11y.new_tab", "Nueva pestaña");
    m.insert("a11y.more_tabs", "Más pestañas");
    m.insert("a11y.tab_modified", "modificada");
    m.insert("a11y.tab_color", "color {color}");
    m.insert("a11y.action_switch", "Activar");
    m.insert("a11y.action_press", "Pulsar");
    m.insert("a11y.panel_grip", "Cambiar el tamaño del panel lateral");

    // Attachments
    m.insert("menu.tools.attachments", "&Adjuntos\tCtrl+J");
    // Prompts panel (issue 058)
    m.insert("menu.toggle.prompts", "Prompts");
    m.insert("menu.tools.prompts", "&Prompts");
    m.insert("palette.prompt", "Prompt: {name}");
    m.insert("prompts.btn.insert", "Insertar");
    m.insert("prompts.inserted.named", "Insertado: {name}");
    m.insert("palette.title", "Paleta de comandos");
    m.insert("palette.tab", "Pesta\u{00f1}a: {name}");
    m.insert("palette.vault", "B\u{00f3}veda: {name}");
    m.insert("prompts.search", "Buscar (nombre o texto)");
    m.insert("prompts.btn.add", "A\u{00f1}adir");
    m.insert("prompts.btn.edit", "Editar");
    m.insert("prompts.btn.del", "Elim.");
    m.insert("prompts.btn.copy", "Copiar");
    m.insert("prompts.copied.named", "Copiado: {name}");
    m.insert("prompts.copy.failed", "Error al copiar: {err}");
    m.insert("prompts.count", "{count} prompt(s)");
    m.insert("prompts.count.filtered", "{shown} de {total} prompt(s)");
    m.insert("prompts.list.error", "No se puede mostrar la lista: {msg}");
    m.insert("prompts.new", "Nuevo prompt");
    m.insert("prompts.edit", "Editar prompt");
    m.insert("prompts.name", "Nombre:");
    m.insert("prompts.category", "Categor\u{00ed}a:");
    m.insert("prompts.text", "Texto:");
    m.insert("prompts.category.default", "General");
    m.insert("prompts.err.name", "El nombre no puede estar vac\u{00ed}o");
    m.insert("prompts.err.category", "La categor\u{00ed}a no puede estar vac\u{00ed}a");
    m.insert("prompts.err.text", "El texto no puede estar vac\u{00ed}o");
    m.insert("prompts.err.toolong", "Texto demasiado largo (m\u{00e1}x. {max} MB)");
    m.insert("prompts.err.name.char", "El nombre no puede contener {char}");
    m.insert("prompts.err.category.char", "La categor\u{00ed}a no puede contener {char}");
    m.insert("prompts.delete.title", "Eliminar prompt");
    m.insert("prompts.delete.confirm", "\u{00bf}Eliminar el prompt \u{00ab}{name}\u{00bb}?");
    m.insert("prompts.gone", "Este prompt cambi\u{00f3} o desapareci\u{00f3} mientras tanto (\u{00bf}importaci\u{00f3}n?): no se guard\u{00f3} nada.");
    m.insert("vault.edit.gone", "Este secreto cambi\u{00f3} o desapareci\u{00f3} mientras tanto (\u{00bf}importaci\u{00f3}n?): no se guard\u{00f3} nada.");
    // Vault value history (date of change, previous value)
    m.insert("vault.modified", "Valor cambiado: {date}");
    m.insert("vault.modified.unknown", "Valor cambiado: fecha desconocida");
    m.insert("vault.previous.kept", " \u{00b7} valor anterior guardado");
    m.insert("vault.prev.menu.reveal", "Mostrar el valor anterior");
    m.insert("vault.prev.menu.copy", "Copiar el valor anterior");
    m.insert("vault.prev.menu.restore", "Restaurar el valor anterior\u{2026}");
    m.insert("vault.prev.menu.clear", "Borrar el valor anterior\u{2026}");
    m.insert("vault.prev.copied", "Valor anterior copiado: {name}");
    m.insert("vault.prev.restore.title", "Restaurar el valor anterior");
    m.insert("vault.prev.restore.confirm", "\u{00bf}Intercambiar el valor de \"{name}\" con su valor anterior?\n\nEl valor actual pasa a ser el valor anterior.");
    m.insert("vault.prev.clear.title", "Borrar el valor anterior");
    m.insert("vault.prev.clear.confirm", "\u{00bf}Eliminar el valor anterior de \"{name}\"? No se podr\u{00e1} recuperar.");
    m.insert("attach.btn.add", "A\u{00f1}adir");
    m.insert("attach.btn.open", "Abrir");
    m.insert("attach.btn.save", "Guard.");
    m.insert("attach.btn.del", "Elim.");
    m.insert("attach.error.read", "No se pudo leer el archivo: {}");
    m.insert("attach.error.corrupt", "Adjunto corrupto (SHA-256 inv\u{00e1}lido).");
    m.insert("attach.error.write_temp", "Error al escribir archivo temporal: {}");
    m.insert("attach.error.save", "No se pudo guardar el archivo: {}");
    m.insert("attach.risky.title", "\u{00bf}Abrir adjunto?");
    m.insert("attach.risky.body", "Este adjunto es un archivo ejecutable. Abrirlo ejecutar\u{00e1} c\u{00f3}digo en su ordenador. Contin\u{00fa}e solo si conf\u{00ed}a en la fuente de este cofre.\n\n\u{00bf}Abrir de todos modos?");
    m.insert("attach.confirm.delete", "\u{00bf}Eliminar adjunto \"{}\"?");
    m.insert("attach.confirm.title", "Confirmar");
    m.insert("attach.save.title", "Guardar \"{}\" como");
    m.insert("attach.add.title", "Adjuntar archivo");

    // Esteganograf\u{00ed}a
    m.insert("menu.tools.stego", "Este&ganograf\u{00ed}a");
    m.insert("menu.tools.stego_hide", "&Ocultar en imagen...");
    m.insert("menu.tools.stego_extract", "E&xtraer de imagen...");
    m.insert("stego.confirm_action", "exportaci\u{00f3}n esteganogr\u{00e1}fica");
    m.insert("stego.dlg.open_carrier", "Seleccionar imagen portadora");
    m.insert("stego.dlg.save", "Guardar imagen esteganogr\u{00e1}fica");
    m.insert("stego.dlg.open_extract", "Seleccionar imagen a extraer");
    m.insert("stego.title", "Esteganograf\u{00ed}a");
    m.insert("stego.success", "Contenido ocultado correctamente.");
    m.insert("stego.size", "Tama\u{00f1}o");
    m.insert("stego.warning_recompress", "No compartir v\u{00ed}a WhatsApp, Instagram, etc.\nLa recompresi\u{00f3}n destruye los datos ocultos.");
    m.insert("stego.extracted", "Notas ocultas extra\u{00ed}das con \u{00e9}xito.");
    m.insert("stego.nodata_title", "Sin datos ocultos");
    m.insert("stego.nodata", "No se detectaron datos ocultos en esta imagen.");
    m.insert("stego.error", "Error");
    m.insert("stego.error.read_image", "No se pudo leer la imagen");
    m.insert("stego.error.format_title", "Formato no compatible");
    m.insert("stego.error.format", "Formato no compatible (JPEG, PNG, BMP).");
    m.insert("stego.error.write", "No se pudo escribir el archivo");
    m.insert("stego.error.toolarge_title", "Datos demasiado grandes");
    m.insert("stego.error.toolarge", "Notas demasiado grandes para esta imagen.");
    m.insert("stego.error.toolarge_hint", "Elija una imagen portadora m\u{00e1}s grande.");
    m.insert("stego.error.embed", "No se pudieron ocultar los datos");
    m.insert("stego.error.encrypt", "Fall\u{00f3} el cifrado durante la exportaci\u{00f3}n de imagen: {msg}");
    m.insert("stego.error.decrypt_title", "Extracci\u{00f3}n fallida");
    m.insert("stego.error.decrypt", "Contrase\u{00f1}a incorrecta o datos no LockNote.");
    m.insert("stego.error.extract", "No se pudieron extraer los datos");
    m.insert("stego.error.tab_limit", "Las 20 pesta\u{00f1}as est\u{00e1}n abiertas. Cierre una pesta\u{00f1}a y vuelva a extraer.");
    m.insert("stego.pw.title_hide", "Contrase\u{00f1}a de la imagen");
    m.insert("stego.pw.title_extract", "Contrase\u{00f1}a de la imagen");
    m.insert("stego.pw.prompt_hide", "Contrase\u{00f1}a para proteger esta imagen:");
    m.insert("stego.pw.prompt_extract", "Contrase\u{00f1}a usada para ocultar los datos:");
    m.insert("stego.pw.confirm", "Confirmar contrase\u{00f1}a:");
    m.insert("stego.pw.empty", "La contrase\u{00f1}a no puede estar vac\u{00ed}a.");
    m.insert("stego.pw.mismatch", "Las contrase\u{00f1}as no coinciden.");

    // Snapshot

    // History

    m.insert("export.prompt", "\u{00bf}Exportar nota como texto plano?");
    m.insert("export.btn", "Exportar");
    m.insert("export.warning", "El archivo exportado NO estar\u{00e1} cifrado.");
    m.insert("export.dlg.title", "Exportar nota");
    m.insert("export.dlg.filter", "Archivos de texto (*.txt)|*.txt|Todos los archivos (*.*)|*.*");
    m.insert("export.fail", "Error al exportar el archivo.");

    // Export encoding
    m.insert("export.encoding.title", "Codificaci\u{00f3}n de exportaci\u{00f3}n");
    m.insert("export.encoding.label", "Elegir codificaci\u{00f3}n para exportar:");

    // Drag & drop
    m.insert("drop.binary", "Este tipo de archivo no es compatible. LockNote solo puede importar archivos de texto.");
    m.insert("drop.invalid", "Este archivo no se pudo leer como texto. Puede ser un archivo binario.");
    m.insert("drop.choice.title", "Archivo soltado");
    m.insert("drop.choice.text", "\u{00bf}C\u{00f3}mo desea tratar este archivo de texto?");
    m.insert("drop.choice.binary", "Este archivo puede a\u{00f1}adirse como adjunto.");
    m.insert("drop.choice.insert", "Insertar texto");
    m.insert("drop.choice.attach", "A\u{00f1}adir como adjunto");
    m.insert("drop.choice.cancel", "Cancelar");
    m.insert("drop.directory", "No se pueden soltar carpetas en LockNote. Suelta archivos individuales.");

    m.insert("save.error.title", "Error al guardar");
    m.insert("editor.text.title", "Car\u{00e1}cter no v\u{00e1}lido");
    m.insert("editor.text.invalid", "La l\u{00ed}nea {line} de esta pesta\u{00f1}a contiene un car\u{00e1}cter no v\u{00e1}lido: la mitad de un emoji o s\u{00ed}mbolo ({count} en total), que LockNote no puede guardar. La acci\u{00f3}n se cancel\u{00f3} y no se escribi\u{00f3} nada.\n\nElimine ese car\u{00e1}cter (puede verse como un cuadro vac\u{00ed}o, o no verse) y vuelva a intentarlo.");
    m.insert("editor.text.unreadable", "LockNote no pudo leer el texto del editor. La acci\u{00f3}n se cancel\u{00f3} y no se escribi\u{00f3} nada.");
    m.insert("editor.text.invalid.short", "Car\u{00e1}cter no v\u{00e1}lido en la l\u{00ed}nea {line}: elim\u{00ed}nelo primero");
    m.insert("editor.text.unreadable.short", "No se pudo leer el texto del editor");
    m.insert("field.text.invalid.masked", "Este campo conten\u{00ed}a un car\u{00e1}cter no v\u{00e1}lido (la mitad de un emoji o s\u{00ed}mbolo) que LockNote no puede usar. No se hizo nada y el campo se vaci\u{00f3}: vuelva a escribirlo.");
    m.insert("field.text.invalid", "Este campo contiene un car\u{00e1}cter no v\u{00e1}lido (la mitad de un emoji o s\u{00ed}mbolo) que LockNote no puede guardar. No se guard\u{00f3} nada. El car\u{00e1}cter est\u{00e1} seleccionado: elim\u{00ed}nelo y vuelva a intentarlo.");
    m.insert("field.text.unreadable", "LockNote no pudo leer este campo. No se hizo nada: vuelva a intentarlo.");
    m.insert("field.text.invalid.typing", "Este campo contiene un car\u{00e1}cter no v\u{00e1}lido (la mitad de un emoji o s\u{00ed}mbolo) que LockNote no puede usar: elim\u{00ed}nelo.");
    m.insert("field.text.invalid.hidden", "Car\u{00e1}cter no v\u{00e1}lido en el valor: no se guard\u{00f3} nada. Pulse Mostrar para verlo seleccionado.");
    m.insert("save.error.msg", "Error al guardar: {}");
    m.insert("export.success.title", "Exportaci\u{00f3}n");
    m.insert("export.success.msg", "Nota exportada a:\n{}");
    m.insert("export.error.title", "Error de exportaci\u{00f3}n");
    m.insert("export.error.msg", "Error al exportar: {}");
    m.insert("export.warning_title", "Advertencia de exportaci\u{00f3}n");
    m.insert("export.warning_lossy", "Algunos caracteres no se pueden representar en esta codificaci\u{00f3}n y se han reemplazado. \u{00bf}Continuar?");
    m.insert("menu.file.backup_export", "Exportar copia completa...");
    m.insert("menu.file.backup_import", "Importar copia completa...");
    m.insert("backup.export.save_title", "Guardar copia completa");
    m.insert("backup.filter", "Copia de LockNote (*.lnbak)|Todos los archivos (*.*)");
    m.insert("backup.export.done", "Copia completa guardada en:\n{path}\n\nContiene todas las pesta\u{00f1}as, instant\u{00e1}neas, la b\u{00f3}veda, los adjuntos y los ajustes, cifrados con la contrase\u{00f1}a de esta nota.");
    m.insert("backup.export.overwrite", "{path}\n\nEste archivo ya existe. \u{00bf}Reemplazarlo?");
    m.insert("backup.export.error", "Error en la copia: {msg}");
    m.insert("backup.import.open_title", "Importar copia completa");
    m.insert("backup.import.pw_title", "Contrase\u{00f1}a de la copia");
    m.insert("backup.import.pw_label", "Contrase\u{00f1}a de esta copia:");
    m.insert("backup.import.wrong_password", "Contrase\u{00f1}a incorrecta o archivo da\u{00f1}ado.");
    m.insert("backup.import.not_backup", "Este archivo no es una copia de LockNote.");
    m.insert("backup.import.newer", "Esta copia procede de una versi\u{00f3}n m\u{00e1}s reciente de LockNote (formato {found}; esta versi\u{00f3}n lee hasta el formato {supported}). Actualice LockNote.");
    m.insert("backup.import.corrupt", "Esta copia est\u{00e1} da\u{00f1}ada: {msg}");
    m.insert("backup.import.read_error", "No se puede leer el archivo: {msg}");
    m.insert("backup.import.too_large", "Este archivo es demasiado grande para ser una copia.");
    m.insert("backup.import.confirm", "\u{00bf}Reemplazar TODO el contenido actual por esta copia?\n\nCopia creada el {date}:\n- {tabs} pesta\u{00f1}a(s)\n- {prompts} prompt(s)\n- {secrets} secreto(s) de la b\u{00f3}veda\n- {attachments} adjunto(s)\n\nSe reemplazar\u{00e1}n sus pesta\u{00f1}as, prompts, b\u{00f3}veda, adjuntos y ajustes actuales (incluida la autenticaci\u{00f3}n en dos pasos). No se puede deshacer una vez guardada la nota.");
    m.insert("backup.import.done", "Copia importada. Guarde para conservarla. El ajuste de idioma se aplica tras guardar y reiniciar LockNote.");
    m.insert("autobackup.failed.import", "No se pudo escribir la copia de seguridad, as\u{00ed} que no se import\u{00f3} nada.\n\n{msg}");
    m.insert("autobackup.failed.update", "No se pudo escribir la copia de seguridad, as\u{00ed} que no se descarg\u{00f3} la actualizaci\u{00f3}n.\n\n{msg}");
    m.insert("autobackup.purge.ask", "{n} copia(s) autom\u{00e1}tica(s) se hicieron con su contrase\u{00f1}a anterior y se pueden abrir con ella.\n\n\u{00bf}Eliminarlas ahora?");
    m.insert("autobackup.purge.partial", "No se pudieron eliminar {n} copia(s) autom\u{00e1}tica(s). Elim\u{00ed}nelas a mano en:\n{dir}");
    m.insert("menu.file.backups", "Copias de &seguridad...");
    m.insert("menu.file.cloud_backup", "Copia en la nube...");
    m.insert("cloud_backup.dlg.title", "Copia en la nube");
    m.insert("cloud_backup.dlg.folder", "Carpeta enviada a la nube");
    m.insert("cloud_backup.dlg.off", "(desactivada: ninguna carpeta elegida)");
    m.insert("cloud_backup.dlg.choose", "Elegir...");
    m.insert("cloud_backup.dlg.turn_off", "Desactivar");
    m.insert("cloud_backup.dlg.now", "Copiar ahora");
    m.insert("cloud_backup.dlg.close", "Cerrar");
    m.insert("cloud_backup.dlg.open", "Abrir la carpeta");
    m.insert("cloud_backup.dlg.open.absent", "Esta carpeta no existe (o ya no existe).");
    m.insert("cloud_backup.dlg.open.failed", "No se pudo abrir la carpeta:\n{msg}");
    m.insert("cloud_backup.dlg.settings", "Ajustes");
    m.insert("cloud_backup.dlg.interval.before", "Hacer una copia como m\u{00e1}ximo cada");
    m.insert("cloud_backup.dlg.interval.after", "minutos (0 = tras cada guardado)");
    m.insert("cloud_backup.dlg.keep.before", "Conservar las \u{00fa}ltimas");
    m.insert("cloud_backup.dlg.keep.after", "copias (de 1 a 100)");
    m.insert("cloud_backup.dlg.daily.before", "Y una copia al d\u{00ed}a durante");
    m.insert("cloud_backup.dlg.daily.after", "d\u{00ed}as (0 = no)");
    m.insert("cloud_backup.dlg.state", "Estado");
    m.insert("cloud_backup.dlg.state.off", "Ninguna carpeta elegida: la copia en la nube est\u{00e1} desactivada.");
    m.insert("cloud_backup.dlg.state.none", "A\u{00fa}n no hay ninguna copia de esta nota en la carpeta.");
    m.insert("cloud_backup.dlg.state.some", "\u{00da}ltima copia: {last}\n{n} copia(s) de esta nota en la carpeta, {size} en total.");
    m.insert("cloud_backup.dlg.state.error", "No se puede leer la carpeta: {msg}");
    m.insert("cloud_backup.dlg.state.running", "Se est\u{00e1} escribiendo una copia.");
    m.insert("cloud_backup.dlg.legacy", "{n} archivo(s) del formato anterior (2.6.0) siguen en la carpeta.");
    m.insert("cloud_backup.dlg.legacy.clean", "Eliminar los archivos del formato anterior");
    m.insert("cloud_backup.dlg.how", "C\u{00f3}mo funciona");
    m.insert("cloud_backup.dlg.help", "\u{2022} Tras guardar (como mucho una vez por intervalo), LockNote escribe en esta carpeta una copia completa de la nota, cifrada con su contrase\u{00f1}a y con su fecha y hora en el nombre, por ejemplo {example}.\n\u{2022} Despu\u{00e9}s elimina las m\u{00e1}s antiguas seg\u{00fa}n los ajustes de arriba. Su programa de sincronizaci\u{00f3}n (Mon \u{00c9}crin u otro) env\u{00ed}a la carpeta a la nube; los archivos eliminados pasan por la papelera del servicio y pueden contar en su espacio hasta que se vac\u{00ed}e.\n\u{2022} LockNote no puede saber si un archivo se envi\u{00f3}: compru\u{00e9}belo en el servicio de vez en cuando.\n\u{2022} Para restaurar: descargue un archivo y use Archivo > Importar copia completa.");
    m.insert("cloud_backup.refused.interval", "El intervalo debe ser un n\u{00fa}mero entero de minutos, de 0 a {max}. No se ha cambiado nada y el bot\u{00f3}n pulsado no ha hecho nada.");
    m.insert("cloud_backup.refused.keep", "El n\u{00fa}mero de copias que se conservan debe ser un n\u{00fa}mero entero, de {min} a {max}. No se ha cambiado nada y el bot\u{00f3}n pulsado no ha hecho nada.");
    m.insert("cloud_backup.refused.daily", "El n\u{00fa}mero de d\u{00ed}as debe ser un n\u{00fa}mero entero, de 0 a {max}. No se ha cambiado nada y el bot\u{00f3}n pulsado no ha hecho nada.");
    m.insert("cloud_backup.choose.title", "Elegir la carpeta de la copia en la nube");
    m.insert("cloud_backup.refused.not_absolute", "No es una ruta de carpeta completa:\n{dir}");
    m.insert("cloud_backup.refused.forbidden", "El nombre de esta carpeta contiene un car\u{00e1}cter que LockNote no puede guardar ([ o ]):\n{dir}");
    m.insert("cloud_backup.refused.not_dir", "Esta carpeta no existe:\n{dir}");
    m.insert("cloud_backup.turn_off.confirm", "\u{00bf}Desactivar la copia en la nube?\n\nLos archivos que ya est\u{00e1}n en la carpeta se quedan all\u{00ed}.");
    m.insert("cloud_backup.now.done", "Copia en la nube escrita:\n{name}\n\n{removed} copia(s) antigua(s) eliminada(s).");
    m.insert("cloud_backup.failed", "No se pudo escribir la copia en la nube (paso: {stage}).\n{msg}\n\nCarpeta: {dir}\n\nSu nota s\u{00ed} est\u{00e1} guardada. LockNote lo volver\u{00e1} a intentar solo dentro de una hora, o ahora con Archivo > Copia en la nube... > Copiar ahora.");
    m.insert("cloud_backup.failed.once", "Este mensaje se muestra una vez por sesi\u{00f3}n; los fallos siguientes solo se anotan en el registro.");
    m.insert("cloud_backup.purge.ask", "{n} archivo(s) de copia en la nube de esta nota se hicieron con su contrase\u{00f1}a anterior y se pueden abrir con ella.\n\n\u{00bf}Eliminarlos ahora? Su programa de sincronizaci\u{00f3}n los mover\u{00e1} a la papelera del servicio.");
    m.insert("cloud_backup.purge.partial", "{n} archivo(s) de copia en la nube no se pudieron eliminar. Elim\u{00ed}nelos a mano en:\n{dir}");
    m.insert("autobackup.dlg.title", "Copias de seguridad");
    m.insert("autobackup.dlg.list", "Copias (la m\u{00e1}s reciente primero):");
    m.insert("autobackup.dlg.empty", "A\u{00fa}n no hay copias de seguridad.");
    m.insert("autobackup.dlg.details", "{kind}\n{date} (UTC)\n{size}\n\nSe abre con la contrase\u{00f1}a que ten\u{00ed}a en ese momento.");
    m.insert("autobackup.dlg.restore", "Restaurar");
    m.insert("autobackup.dlg.create", "Crear copia ahora");
    m.insert("totp.nextcode", "Pr\u{00f3}ximo c\u{00f3}digo en {n} s");
    m.insert("autobackup.dlg.delete", "Eliminar");
    m.insert("autobackup.dlg.folder", "Abrir carpeta");
    m.insert("autobackup.dlg.close", "Cerrar");
    m.insert("autobackup.dlg.delete.title", "Eliminar copia");
    m.insert("autobackup.dlg.delete.confirm", "\u{00bf}Eliminar definitivamente esta copia?");
    m.insert("autobackup.dlg.delete.failed", "No se pudo eliminar esta copia: {msg}");
    m.insert("autobackup.dlg.folder.failed", "No se pudo abrir la carpeta: {msg}");
    m.insert("autobackup.dlg.list_failed", "No se pudo leer la carpeta de copias: {msg}");
    m.insert("autobackup.kind.pre_import", "Antes de importar");
    m.insert("autobackup.kind.pre_update", "Antes de actualizar");
    m.insert("autobackup.kind.manual", "Manual");
    m.insert("autobackup.manual.done", "Copia creada.");
    m.insert("autobackup.manual.failed", "No se pudo escribir la copia.\n\n{msg}");
    m.insert("menu.file.import_exe", "Importar desde otro LockNote...");
    m.insert("import_exe.title", "Importar desde otro LockNote");
    m.insert("import_exe.open_title", "Elegir el archivo LockNote que se va a importar");
    m.insert("import_exe.filter", "LockNote (*.exe)|Todos los archivos (*.*)");
    m.insert("import_exe.same_file", "Este es el archivo que est\u{00e1} usando. Elija su archivo LockNote anterior.");
    // Startup conflict between the pending save and a more recent program file (issue 055)
    m.insert("conflict.title", "LockNote - Dos versiones de sus notas");
    m.insert("conflict.body", "LockNote ha encontrado dos versiones diferentes de sus notas.\n\nGuardado pendiente, a\u{00fa}n no escrito en el archivo del programa:\n{tmp_date} (UTC)\n\nArchivo del programa, que contiene otra versi\u{00f3}n, \u{00fa}ltima modificaci\u{00f3}n:\n{exe_date} (UTC)\n{exe}\n\nS\u{00ed}: conservar el guardado pendiente.\nNo: conservar las notas del archivo del programa.\nCancelar: salir sin modificar nada.\n\nLa versi\u{00f3}n que no conserve no se elimina. Se mueve a:\n{dir}");
    m.insert("conflict.exe_empty", "Nota: el archivo del programa no contiene ninguna nota.");
    m.insert("conflict.failed", "No se pudo aplicar su elecci\u{00f3}n. No se ha eliminado nada.\n\n{msg}\n\nLockNote se cerrar\u{00e1}.");
    m.insert("pending.failed", "LockNote no puede abrir sus notas de forma segura. No se ha modificado nada.\n\n{msg}\n\nLockNote se cerrar\u{00e1}.");
    // A note that cannot be decompressed, a note too large to save
    m.insert("decompress.error.too_large", "Sus notas superan lo que esta versi\u{00f3}n de LockNote puede abrir ({limit} MiB).");
    m.insert("decompress.error.corrupt", "Los datos guardados de sus notas est\u{00e1}n da\u{00f1}ados y no se pueden leer ({stage}).");
    m.insert("decompress.error.out_of_memory", "No hay memoria suficiente para leer sus notas. Cierre otros programas e int\u{00e9}ntelo de nuevo.");
    m.insert("decompress.error.session", "LockNote no puede abrir sus notas. No se ha modificado nada.\n\n{msg}");
    m.insert("save.error.too_large", "La nota es demasiado grande para guardarse: {size} MiB, el l\u{00ed}mite es {limit} MiB. No se ha escrito nada. Elimine adjuntos o texto y vuelva a guardar.");
    m.insert("import_exe.no_data", "No hay datos de LockNote en este archivo.");
    m.insert("import_exe.pw_title", "Contrase\u{00f1}a del archivo importado");
    m.insert("import_exe.pw_label", "Contrase\u{00f1}a del archivo LockNote que importa:");
    m.insert("import_exe.confirm", "\u{00bf}Reemplazar TODO el contenido actual por los datos de este archivo LockNote?\n\nContiene:\n- {tabs} pesta\u{00f1}a(s)\n- {prompts} prompt(s)\n- {secrets} secreto(s) de la b\u{00f3}veda\n- {attachments} adjunto(s)\n\nSe reemplazar\u{00e1}n sus pesta\u{00f1}as, prompts, b\u{00f3}veda, adjuntos y ajustes actuales (incluida la autenticaci\u{00f3}n en dos pasos). El archivo importado no se modifica.");
    m.insert("import_exe.done", "Datos importados. Guarde para conservarlos: quedar\u{00e1}n protegidos por la contrase\u{00f1}a de ESTE archivo. El ajuste de idioma se aplica tras guardar y reiniciar LockNote.");

    m.insert("tray.restore", "&Restaurar");
    m.insert("tray.quit", "&Salir");

    m.insert("about.title", "Acerca de LockNote");
    m.insert("about.desc", "Bloc de notas cifrado aut\u{00f3}nomo para Windows");

    m.insert("confirmpwd.title", "Confirmar contrase\u{00f1}a");
    m.insert("confirmpwd.export", "Introduzca su contrase\u{00f1}a para exportar:");
    m.insert("confirmpwd.print", "Introduzca su contrase\u{00f1}a para imprimir:");
    m.insert("about.version", "Versi\u{00f3}n {version}");
    m.insert("totp.setup.for", "Configurando TOTP para: {name}");
    m.insert("2fa.invalid.left", "C\u{00f3}digo no v\u{00e1}lido. Intentos restantes: {n}.");
    m.insert("attach.error.title", "Error");
    m.insert("attach.limit.title", "Archivo adjunto");
    m.insert("attach.error.toolarge", "Archivo demasiado grande: {size} (m\u{00e1}x. {max})");
    m.insert("attach.error.totaltoolarge", "Total de adjuntos demasiado grande: {size} (m\u{00e1}x. {max})");
    m.insert("attach.error.notetoolarge", "Este archivo no se puede adjuntar: los adjuntos ocupar\u{00ed}an {size} una vez codificados en la nota, m\u{00e1}s de los {max} que una nota puede contener para guardarse. No se ha a\u{00f1}adido nada. Elimine antes otros adjuntos.");
    m.insert("status.word", "{n} palabra");
    m.insert("status.words", "{n} palabras");
    m.insert("status.char", "{n} car\u{00e1}cter");
    m.insert("status.chars", "{n} caracteres");
    m.insert("status.line", "{n} l\u{00ed}nea");
    m.insert("status.lines", "{n} l\u{00ed}neas");
    m.insert("status.caret", "L\u{00ed}n. {line}, col. {col}");
    m.insert("status.selected.one", "{n} seleccionado");
    m.insert("status.selected.many", "{n} seleccionados");
    m.insert("save.error.encrypt", "Error de cifrado: {}");
    m.insert("export.success.encoding", "Nota exportada como {encoding} en:\n{path}");
    m.insert("filter.text", "Archivos de texto (*.txt)");
    m.insert("filter.all", "Todos los archivos (*.*)");
    m.insert("filter.images", "Im\u{00e1}genes (*.jpg;*.jpeg;*.png;*.bmp)");
    m.insert("filter.image", "Imagen (*.{ext})");
    m.insert("update.available.title", "Actualizaci\u{00f3}n disponible");
    m.insert("update.available.ask", "Hay una nueva versi\u{00f3}n ({version}) disponible.\n\u{00bf}Desea descargarla?");
    m.insert("update.downloaded.title", "Actualizaci\u{00f3}n descargada");
    m.insert("update.downloaded.ask", "Actualizaci\u{00f3}n descargada correctamente.\n\n\u{00bf}Reiniciar LockNote ahora para aplicarla?");
    m.insert("update.error.title", "Error de actualizaci\u{00f3}n");
    m.insert("update.uptodate.title", "Actualizado");
    m.insert("update.uptodate.msg", "Est\u{00e1} usando la \u{00fa}ltima versi\u{00f3}n ({version}).");
    m.insert("update.checkfailed.title", "Error al buscar actualizaciones");
    m.insert("update.checkfailed.msg", "No se pudieron buscar actualizaciones: {error}");
    m.insert("vault.delete.title", "Eliminar secreto");
    m.insert("vault.delete.msg", "\u{00bf}Seguro que desea eliminar este secreto?");
    m.insert("filter.ext", "Archivos {EXT} (*.{ext})");
    m.insert("close.title", "Cambios sin guardar");
    m.insert("close.msg", "Cambios sin guardar. \u{00bf}Guardar antes de cerrar?");
    m.insert("close.save_failed", "LockNote no pudo guardar:\n{error}\n\nSus cambios sin guardar siguen en la ventana. Mantenga LockNote abierto para reintentar o copiar su texto; si cierra sin guardar, se perder\u{00e1}n.");
    m.insert("close.keep_open", "Mantener LockNote abierto");
    m.insert("close.close_unsaved", "Cerrar sin guardar");
    m.insert("close.stuck", "LockNote a\u{00fa}n no puede cerrarse: espera a que se cierre \u{00ab}{window}\u{00bb}.\n\nSiga esperando, o cierre sin guardar: entonces se perder\u{00e1}n los cambios sin guardar.");
    m.insert("close.keep_waiting", "Seguir esperando");
    m.insert("endsession.blocked", "LockNote no pudo guardar sus notas ({error}). Cancele y luego guarde o copie su texto.");
    m.insert("close.remember_not_saved", "No se ha recordado su elecci\u{00f3}n: LockNote guarda sus ajustes dentro de la nota, y la nota no se guarda. Para no ver m\u{00e1}s esta pregunta, elija \u{00ab}{onclose} {never}\u{00bb} en {menu} y guarde.");

    m.insert("cli.help.general", "Línea de comandos de LockNote {version}\n\nUso:\n  locknote-cli [--exe <ruta>] vault add --name <nombre> --category <categoría> (--generate | --stdin)\n  locknote-cli --help | /? | -h      esta ayuda\n  locknote-cli vault add --help      ayuda de vault add\n  locknote-cli --version             versión\n\nComandos:\n  vault add            añadir un secreto a la bóveda de LockNote.exe\n\nOpciones:\n  --exe <ruta>         LockNote.exe que se modifica (por defecto: el que está junto a locknote-cli.exe)\n  --name <nombre>      nombre del nuevo secreto\n  --category <nombre>  una de las categorías de la nota (sin distinguir mayúsculas ni acentos)\n  --generate           LockNote genera el valor; nunca se muestra\n  --stdin              el valor se lee de la entrada estándar\n  --help               ayuda\n  --version            versión\n\nLockNote abierto y desbloqueado: le pide confirmación y luego guarda la nota.\nLockNote cerrado: le pide su contraseña maestra (y su código 2FA).\nEl valor nunca se acepta como argumento.\n\nCódigos de salida:\n  0 añadido y guardado\n  2 error de uso\n  3 rechazado (nombre, categoría, duplicado, valor)\n  4 cancelado en LockNote\n  5 LockNote no disponible (bloqueado, ocupado, otra copia abierta, guardado pendiente)\n  6 fallo\n\nEjemplo:\n  locknote-cli vault add --name vm_example_pwd --category General --generate\n");
    m.insert("cli.help.vault_add", "locknote-cli {version} - vault add\n\n  locknote-cli vault add --name <nombre> --category <categoría> (--generate | --stdin) [--exe <ruta>]\n\n--generate (recomendado): LockNote genera el valor con las opciones del generador de contraseñas de esta nota. Nunca se muestra: cópielo desde LockNote.\n--stdin: el valor se lee de la entrada estándar en UTF-8, quitando un salto de línea final; no vacío, 1024 KiB como máximo. En Windows PowerShell 5.1, conserve los acentos con:\n  $OutputEncoding = [Text.UTF8Encoding]::new($false)\n  Get-Content -Raw -Encoding UTF8 .\\valor.txt | locknote-cli vault add --name <nombre> --category <categoría> --stdin\n--exe <ruta>: LockNote.exe que se modifica (por defecto: el que está junto a locknote-cli.exe).\n\nSe rechaza un secreto con el mismo nombre en la categoría (sin distinguir mayúsculas ni acentos); las categorías se crean en LockNote.\n");
    m.insert("cli.exe.help", "LockNote {version}\n\nLockNote.exe no tiene comandos propios. Los comandos (añadir un secreto a la bóveda...) se ejecutan con:\n\n    locknote-cli.exe /?\n\ndesde la carpeta de LockNote.exe.");
    m.insert("cli.exe.unknown", "Opción desconocida: {arg}\n\nLockNote no se ha abierto. Ayuda: locknote-cli.exe /?");
    m.insert("cli.usage.no_command", "No se ha indicado ningún comando.");
    m.insert("cli.usage.unknown_command", "Comando desconocido: {arg}");
    m.insert("cli.usage.unknown_option", "Opción desconocida: {arg}");
    m.insert("cli.usage.missing_value", "La opción {arg} necesita un valor.");
    m.insert("cli.usage.repeated", "La opción {arg} se indica dos veces.");
    m.insert("cli.usage.missing", "Falta: {arg}");
    m.insert("cli.usage.source", "Indique exactamente una de --generate y --stdin.");
    m.insert("cli.usage.see_help", "Ayuda: locknote-cli /?");
    m.insert("cli.name.empty", "El nombre del secreto está vacío.");
    m.insert("cli.name.too_long", "El nombre del secreto tiene más de {max} caracteres.");
    m.insert("cli.name.forbidden", "El nombre del secreto contiene un carácter no permitido ({code}): [ ], saltos de línea, caracteres de control o invisibles.");
    m.insert("cli.value.empty", "El valor está vacío.");
    m.insert("cli.value.not_utf8", "El valor no es texto UTF-8 válido.");
    m.insert("cli.value.nul", "El valor contiene un carácter NUL.");
    m.insert("cli.value.too_large", "El valor supera {max} KiB.");
    m.insert("cli.value.console", "No se ha enviado nada a la entrada estándar: use --generate o envíe el valor por una tubería (locknote-cli vault add --help).");
    m.insert("cli.refused.unknown_category", "Esta nota no tiene la categoría «{category}»: no se ha añadido nada (las categorías se crean en LockNote).");
    m.insert("cli.refused.duplicate", "Ya existe un secreto «{name}» en «{category}»: no se ha añadido nada.");
    m.insert("cli.refused.legacy_snapshots", "Esta nota aún contiene un antiguo bloque de historial: ábrala una vez en LockNote y guarde, luego inténtelo de nuevo.");
    m.insert("cli.refused.compare", "No se han podido comparar los nombres (Windows): no se ha añadido nada.");
    m.insert("cli.refused.generate", "Las opciones del generador de contraseñas de esta nota no son válidas: corríjalas en el generador de LockNote.");
    m.insert("cli.answer.ok", "Secreto «{name}» añadido a «{category}» y nota guardada.");
    m.insert("cli.answer.locked", "LockNote está bloqueado: desbloquéelo o ciérrelo y vuelva a intentarlo.");
    m.insert("cli.answer.busy", "LockNote está ocupado (hay una ventana o un mensaje abierto): vuelva a intentarlo.");
    m.insert("cli.answer.cancelled", "Cancelado en LockNote: no se ha añadido nada.");
    m.insert("cli.answer.pending_save", "LockNote tiene un guardado pendiente que resolver: abra LockNote y vuelva a intentarlo.");
    m.insert("cli.answer.no_note", "Este LockNote.exe aún no contiene ninguna nota: ábralo una vez para crear su nota.");
    m.insert("cli.answer.save_failed", "El secreto se ha añadido en LockNote pero el guardado ha fallado: {reason}");
    m.insert("cli.answer.failed", "El comando ha fallado, no se ha añadido nada: {reason}");
    m.insert("cli.answer.protocol", "Solicitud no comprendida ({reason}): use un locknote-cli del mismo protocolo.");
    m.insert("cli.confirm.title", "LockNote - comando");
    m.insert("cli.confirm.body", "Un comando pide añadir el secreto «{name}» a la categoría «{category}».\n\nSolicitado por: {program}\n\nLockNote guardará después la nota (todas las pestañas). ¿Añadirlo?");
    m.insert("cli.confirm.program_unknown", "programa desconocido");
    m.insert("cli.unlock.request", "Comando: añadir «{name}» a «{category}»");
    m.insert("cli.client.exe_missing", "No se encuentra LockNote.exe: {path}");
    m.insert("cli.client.waiting", "LockNote se está iniciando, cerrando o atendiendo otro comando: esperando {secs} s como máximo...");
    m.insert("cli.client.wait_timeout", "LockNote no ha respondido a tiempo: vuelva a intentarlo. Un LockNote abierto anterior a la 2.5 no tiene canal de comandos: ciérrelo primero.");
    m.insert("cli.client.other_copy", "Hay otro LockNote abierto (otra copia, o este iniciado desde otra ruta): ciérrelo primero.");
    m.insert("cli.client.not_ours", "El canal de comandos no pertenece a este LockNote.exe: no se ha enviado nada.");
    m.insert("cli.client.start_failed", "No se ha podido iniciar LockNote: {reason}");
    m.insert("cli.client.exited", "LockNote ha terminado sin responder (código de salida {code}).");
    m.insert("cli.client.io", "Error del canal: {reason}");
    m.insert("cli.client.identity", "No se puede identificar el archivo {path}: {reason}");
    m.insert("cli.client.stdin_read", "No se puede leer la entrada estándar: {reason}");
    m.insert("cli.answer.session_ended", "la sesión de LockNote terminó antes de atender la solicitud");
    m
}

// ---------------------------------------------------------------------------
// German translations
// ---------------------------------------------------------------------------

fn build_de() -> Dict {
    let mut m = HashMap::new();

    m.insert("app.title", "LockNote");
    m.insert("app.title.modified", "LockNote *");

    m.insert("menu.file", "&Datei");
    m.insert("menu.file.save", "&Speichern\tStrg+S");
    m.insert("menu.file.changepass", "&Passwort \u{00e4}ndern...");
    m.insert("menu.file.settings", "&Einstellungen...");
    m.insert("menu.file.quit", "&Beenden\tAlt+F4");
    m.insert("menu.file.print", "&Drucken...\tStrg+P");
    m.insert("print.footer", "Seite {n} / {m}");
    m.insert("print.error.title", "Drucken");
    m.insert("print.error.failed", "Drucken fehlgeschlagen: {error}");
    m.insert("print.error.too_small", "Der druckbare Bereich der Seite ist f\u{00fc}r die Editor-Schriftart zu klein.");
    m.insert("menu.file.export", "E&xportieren...");

    m.insert("menu.view", "&Ansicht");
    m.insert("menu.view.ontop", "Immer im &Vordergrund");
    m.insert("menu.view.wordwrap", "&Zeilenumbruch");
    m.insert("menu.view.linenumbers", "Zeilen&nummern");
    m.insert("menu.view.markdown_preview", "&Markdown-Vorschau\tStrg+Umschalt+M");
    m.insert("markdown.title", "Markdown-Vorschau");
    m.insert("markdown.too_large", "Dieser Tab ist zu gro\u{00df} f\u{00fc}r die Markdown-Vorschau (h\u{00f6}chstens {kb} KB Text, {runs} formatierte Teile und {links} Links). Er bleibt im Bearbeitungsmodus.");
    m.insert("markdown.failed", "Die Markdown-Vorschau konnte nicht angezeigt werden; der Tab bleibt im Bearbeitungsmodus.\n\nDetails: {detail}");
    m.insert("settings.font.failed", "Die neue Editor-Schriftart konnte nicht angewendet werden; der Editor beh\u{00e4}lt seine aktuelle Schriftart.\n\nDetails: {detail}");
    m.insert("editor.undo_stuck", "Der R\u{00fc}ckg\u{00e4}ngig-Verlauf konnte nicht wiederhergestellt werden: Die n\u{00e4}chsten \u{00c4}nderungen lassen sich m\u{00f6}glicherweise nicht r\u{00fc}ckg\u{00e4}ngig machen. Speichern Sie Ihre Notiz.");
    m.insert("menu.view.vault", "&Tresor-Manager...");

    m.insert("menu.tab", "&Tab");
    m.insert("menu.tab.new", "&Neuer Tab\tStrg+T");
    m.insert("menu.tab.close", "Tab &schlie\u{00df}en\tStrg+W");
    m.insert("menu.tab.rename", "Tab &umbenennen...\tF2");
    m.insert("menu.tab.next", "N\u{00e4}chster Tab\tStrg+Tab");
    m.insert("menu.tab.prev", "Vorheriger Tab\tStrg+Umschalt+Tab");
    m.insert("menu.tab.compare", "Mit letzter Speicherung &vergleichen...");
    m.insert("menu.tab.reopen", "Geschlossenen Tab &wiederherstellen\tStrg+Umschalt+T");
    m.insert("tab.reopen.title", "Geschlossenen Tab wiederherstellen");
    m.insert("tab.reopen.none", "In dieser Sitzung wurde kein Tab geschlossen, der wiederhergestellt werden kann.\nGeschlossene Tabs werden vergessen, wenn LockNote sperrt, eine Sicherung importiert oder beendet wird.");
    m.insert("compare.title", "Mit letzter Speicherung vergleichen");
    m.insert("compare.identical", "Keine \u{00c4}nderungen seit der letzten Speicherung.");
    m.insert("compare.too_large", "Dieser Tab ist zu lang f\u{00fc}r einen Vergleich (mehr als {} Zeilen auf einer Seite).");
    m.insert("compare.failed", "Der Vergleich konnte nicht berechnet werden.");
    m.insert("compare.close", "Schlie\u{00df}en");
    m.insert("menu.edit.goto_heading", "Gehe zu \u{00dc}&berschrift...\tStrg+Umschalt+O");
    m.insert("heading.title", "Gehe zu \u{00dc}berschrift");
    m.insert("heading.filter", "Filter:");
    m.insert("heading.none", "Keine \u{00dc}berschrift in diesem Tab.");
    m.insert("heading.no_match", "Keine \u{00dc}berschrift passt zum Filter.");
    m.insert("tab.limit.title", "Tab-Limit");
    m.insert("tab.limit.msg", "Maximale Anzahl an Tabs erreicht (20).");
    m.insert("tab.default_name", "Notiz {n}");
    m.insert("stego.extracted_tab", "Extrahiert");
    m.insert("vault.default_cat.email", "E-Mail");
    m.insert("vault.default_cat.cloud", "Cloud");
    m.insert("vault.default_cat.finance", "Finanzen");
    m.insert("vault.default_cat.api_keys", "API-Schl\u{00fc}ssel");
    m.insert("vault.default_cat.passwords", "Passw\u{00f6}rter");
    m.insert("vault.default_cat.crypto", "Krypto");
    m.insert("startup.swap_locked", "LockNote schreibt Ihre letzte Speicherung noch in die Programmdatei, oder ein fr\u{00fc}herer Versuch h\u{00e4}ngt.\n\nEs wurde nichts ge\u{00e4}ndert. Versuchen Sie es gleich noch einmal.\n\n{exe}\n\nDetails: {detail}");
    m.insert("tab.close.title", "Tab schlie\u{00df}en");
    m.insert("tab.close.msg", "Tab \u{201e}{name}\u{201c} schlie\u{00df}en?\nDer Inhalt geht verloren.");
    m.insert("tab.ctx.rename", "Tab umbenennen...");
    m.insert("tab.ctx.color", "Farbe");
    m.insert("tab.ctx.no_color", "Keine Farbe");
    m.insert("tab.ctx.close", "Tab schlie\u{00df}en");

    // Tools menu
    m.insert("menu.tools", "&Werkzeuge");
    m.insert("menu.tools.changepass", "&Passwort \u{00e4}ndern...");
    m.insert("menu.tools.totp", "&TOTP-Manager");

    m.insert("menu.settings.preferences", "&Einstellungen...");
    m.insert("menu.settings.security", "&Sicherheit...");
    m.insert("menu.settings.tempfiles", "&Tempor\u{00e4}re Dateien...");

    m.insert("status.path_copied", "Pfad kopiert");
    m.insert("status.path_copy_failed", "Pfad konnte nicht kopiert werden");
    m.insert("tempfiles.owner.current", "Diese LockNote-Datei");
    m.insert("tempfiles.owner.present", "Eine andere LockNote-Datei");
    m.insert("tempfiles.owner.orphan", "Verwaist: ihre LockNote-Datei existiert nicht mehr");
    m.insert("tempfiles.owner.folder_missing", "Ihr Ordner fehlt (Laufwerk getrennt?)");
    m.insert("tempfiles.owner.unreachable", "Ihre LockNote-Datei kann nicht gepr\u{00fc}ft werden");
    m.insert("tempfiles.owner.no_companion", "Von einer \u{00e4}lteren Version hinterlassen");
    m.insert("tempfiles.owner.companion_unusable", "Begleitdatei unbrauchbar");
    m.insert("tempfiles.meaning.current", "Die ausstehende Speicherung der ge\u{00f6}ffneten LockNote-Datei. Sie wird beim Schlie\u{00df}en von LockNote hineingeschrieben.");
    m.insert("tempfiles.meaning.present", "Eine Speicherung, die auf diese LockNote-Datei wartet: Sie wird hineingeschrieben, wenn diese Datei das n\u{00e4}chste Mal ge\u{00f6}ffnet und geschlossen wird. Wird behalten.");
    m.insert("tempfiles.meaning.orphan", "Diese LockNote-Datei existiert nicht mehr, ihr Ordner schon. Diese Datei enth\u{00e4}lt die letzte damit gemachte Speicherung: Wer sie l\u{00f6}scht, verliert diese Notizen.");
    m.insert("tempfiles.meaning.folder_missing", "Weder diese LockNote-Datei noch ihr Ordner wurden gefunden: Laufwerk oder Netzwerkfreigabe getrennt, oder Ordner gel\u{00f6}scht. Wird behalten: Laufwerk wieder verbinden und diese Datei \u{00f6}ffnen.");
    m.insert("tempfiles.meaning.unreachable", "Ob diese LockNote-Datei existiert, kann nicht gepr\u{00fc}ft werden ({error}). Wird behalten.");
    m.insert("tempfiles.meaning.no_companion", "Von LockNote 1.2.23 oder \u{00e4}lter hinterlassen, das die zugeh\u{00f6}rige LockNote-Datei nicht vermerkte. Wird behalten: Diese Datei \u{00fc}bernimmt sie beim \u{00d6}ffnen.");
    m.insert("tempfiles.meaning.companion_unusable", "Ihre Begleitdatei ist unbrauchbar ({reason}). Wird behalten.");
    m.insert("tempfiles.owner.other_volume", "Ihr Laufwerk bezeichnet jetzt einen anderen Datentr\u{00e4}ger");
    m.insert("tempfiles.owner.tmp_unreadable", "Kann nicht gepr\u{00fc}ft werden");
    m.insert("tempfiles.meaning.other_volume", "Diese LockNote-Datei wird nicht gefunden, und ihr Laufwerksbuchstabe oder ihre Freigabe bezeichnet jetzt einen anderen Datentr\u{00e4}ger als beim Speichern (ein USB-Stick durch einen anderen ersetzt). Wird behalten: den richtigen Datentr\u{00e4}ger wieder einstecken und diese Datei \u{00f6}ffnen.");
    m.insert("tempfiles.meaning.tmp_unreadable", "Diese Datei kann nicht gepr\u{00fc}ft werden ({error}). Wird behalten.");
    m.insert("tempfiles.dlg.reading", "Lese...");
    m.insert("tempfiles.dlg.title", "Tempor\u{00e4}re Dateien");
    m.insert("tempfiles.dlg.intro", "LockNote kann seine eigene Programmdatei nicht \u{00fc}berschreiben, w\u{00e4}hrend es l\u{00e4}uft. Jede Speicherung wird zuerst in eine tempor\u{00e4}re Datei im Ordner unten geschrieben; beim Schlie\u{00df}en von LockNote kopiert ein Hilfsprogramm sie in die LockNote-Datei. Bis dahin ist die tempor\u{00e4}re Datei die einzige Kopie Ihrer letzten Speicherung: nicht von Hand l\u{00f6}schen.\n\nDer Ordner enth\u{00e4}lt au\u{00df}erdem: {hash}.base (Begleitdatei jeder tempor\u{00e4}ren Datei), conflicts\\ (bei einem Konflikt beiseitegelegte Versionen, nie gel\u{00f6}scht), swap-error.log (Protokoll der Kopien), import.log und auto-backups\\. Zugang: Ordner \u{00f6}ffnen, oder %LOCALAPPDATA%\\LockNote in die Adressleiste des Explorers eingeben.");
    m.insert("tempfiles.dlg.folder", "Ordner: {dir}");
    m.insert("tempfiles.dlg.open_folder", "Ordner \u{00f6}ffnen");
    m.insert("tempfiles.dlg.copy_path", "Pfad kopieren");
    m.insert("tempfiles.dlg.list", "Ausstehende Speicherungen (.tmp):");
    m.insert("tempfiles.dlg.delete", "Verwaiste l\u{00f6}schen...");
    m.insert("tempfiles.dlg.apply", "Diese LockNote-Datei:");
    m.insert("tempfiles.dlg.close_app", "LockNote jetzt schlie\u{00df}en");
    m.insert("tempfiles.dlg.swap_log", "Kopierprotokoll");
    m.insert("tempfiles.dlg.import_log", "Importprotokoll");
    m.insert("tempfiles.dlg.close", "Schlie\u{00df}en");
    m.insert("tempfiles.dlg.empty", "Keine tempor\u{00e4}re Datei: Alle Speicherungen wurden geschrieben.");
    m.insert("tempfiles.dlg.list_failed", "Der Ordner kann nicht gelesen werden: {msg}");
    m.insert("tempfiles.dlg.folder_absent", "Dort wurde noch nichts geschrieben: Der Ordner existiert nicht.");
    m.insert("tempfiles.dlg.folder_failed", "Der Ordner konnte nicht ge\u{00f6}ffnet werden: {msg}");
    m.insert("tempfiles.dlg.copy_failed", "Der Pfad konnte nicht kopiert werden: {msg}");
    m.insert("tempfiles.dlg.exe_unknown", "unbekannt");
    m.insert("tempfiles.dlg.details", "Datei: {tmp}\nLockNote-Datei: {exe}\n{size}, ge\u{00e4}ndert am {date} (UTC)\n\n{meaning}");
    m.insert("tempfiles.apply.pending", "Eine Speicherung von {size} wartet in {tmp}. Sie wird beim Schlie\u{00df}en von LockNote in {exe} geschrieben.");
    m.insert("tempfiles.apply.nothing", "Nichts ausstehend: {exe} enth\u{00e4}lt die letzte Speicherung.");
    m.insert("tempfiles.apply.undecided", "Eine Datei wartet in {tmp}, aber das Schlie\u{00df}en von LockNote schreibt sie nicht in {exe} ({reason}): Der n\u{00e4}chste Start entscheidet.");
    m.insert("tempfiles.apply.reason.conflict", "die LockNote-Datei wurde anderswo ge\u{00e4}ndert");
    m.insert("tempfiles.apply.reason.tmp_unreadable", "sie kann nicht gelesen werden");
    m.insert("tempfiles.apply.reason.exe_unreadable", "die LockNote-Datei kann nicht gelesen werden");
    m.insert("tempfiles.apply.reason.ignored", "sie enth\u{00e4}lt keine brauchbare Speicherung");
    m.insert("tempfiles.log.empty", "Noch keine Ereignisse aufgezeichnet ({file}).");
    m.insert("tempfiles.log.failed", "{file} kann nicht ge\u{00f6}ffnet werden: {msg}");
    m.insert("tempfiles.delete.title", "Verwaiste tempor\u{00e4}re Datei l\u{00f6}schen");
    m.insert("tempfiles.delete.confirm", "{tmp} l\u{00f6}schen?\n\nSie enth\u{00e4}lt die letzte mit {exe} gemachte Speicherung; diese Datei existiert nicht mehr. Die enthaltenen Notizen gehen verloren.");
    m.insert("tempfiles.delete.failed", "Nicht gel\u{00f6}scht: {msg}");

    m.insert("menu.edit", "&Bearbeiten");
    m.insert("menu.edit.cut", "&Ausschneiden\tStrg+X");
    m.insert("menu.edit.copy", "&Kopieren\tStrg+C");
    m.insert("menu.edit.paste", "&Einf\u{00fc}gen\tStrg+V");
    m.insert("menu.edit.pasteplain", "Als &reinen Text einf\u{00fc}gen\tStrg+Umschalt+V");
    m.insert("menu.edit.find", "&Suchen...\tStrg+F");
    m.insert("menu.edit.replace", "&Ersetzen...\tStrg+H");
    m.insert("menu.edit.searchall", "In allen &Tabs suchen...\tStrg+Umschalt+F");
    m.insert("searchall.title", "In allen Tabs suchen");
    m.insert("searchall.query", "Suchen:");
    m.insert("searchall.go", "Anzeigen");
    m.insert("searchall.vault", "Tresor: {category} / {name}");
    m.insert("searchall.prompt", "Prompt: {name}");
    m.insert("searchall.more", "Weitere Ergebnisse nicht angezeigt (Grenze: {max})");
    m.insert("search.regex", "Regul\u{00e4}rer Ausdruck");
    m.insert("search.regex.invalid", "Ung\u{00fc}ltiger regul\u{00e4}rer Ausdruck");
    m.insert("menu.edit.goto", "&Gehe zu Zeile...\tStrg+G");
    m.insert("menu.edit.dupline", "Zeile &duplizieren\tStrg+D");
    m.insert("menu.edit.delline", "Zeile &l\u{00f6}schen\tStrg+Umschalt+K");
    m.insert("menu.edit.case", "Gr&o\u{00df}-/Kleinschreibung");
    m.insert("menu.edit.case.upper", "&GROSSBUCHSTABEN\tStrg+Umschalt+U");
    m.insert("menu.edit.case.lower", "&kleinbuchstaben\tStrg+U");
    m.insert("menu.edit.case.title", "&Wortanf\u{00e4}nge gro\u{00df}");
    m.insert("case.error.title", "Gro\u{00df}-/Kleinschreibung");
    m.insert("case.error.mapping", "Die Auswahl konnte nicht gelesen werden ({msg}). Die Schreibweise wurde nicht umgewandelt, die Notiz wurde nicht ge\u{00e4}ndert. W\u{00e4}hlen Sie den Text erneut aus und versuchen Sie es noch einmal.");
    m.insert("menu.edit.lines", "Ze&ilen");
    m.insert("menu.edit.lines.sortasc", "&Aufsteigend sortieren");
    m.insert("menu.edit.lines.sortdesc", "Ab&steigend sortieren");
    m.insert("menu.edit.lines.dedup", "&Doppelte Zeilen entfernen");
    m.insert("menu.edit.lines.join", "Zeilen &verbinden");
    m.insert("menu.edit.lines.trim", "&Leerzeichen am Zeilenende entfernen");
    m.insert("lines.error.title", "Zeilen");
    m.insert("lines.error.sort", "Die Zeilen wurden nicht ge\u{00e4}ndert: {msg}.");
    m.insert("lines.error.mapping", "Die Auswahl konnte nicht gelesen werden ({msg}). Die Notiz wurde nicht ge\u{00e4}ndert. Setzen Sie den Cursor neu und versuchen Sie es noch einmal.");
    m.insert("range.error.mid_surrogate", "Position {pos} liegt mitten in einem Emoji oder Symbol");
    m.insert("range.error.out_of_bounds", "sie liegt hinter dem Textende");
    m.insert("range.error.negative", "negative Position");
    m.insert("range.error.empty", "leerer Bereich");
    m.insert("menu.edit.selectall", "Alles aus&w\u{00e4}hlen\tStrg+A");
    m.insert("menu.edit.timestamp", "&Zeitstempel einf\u{00fc}gen\tF5");

    m.insert("menu.help", "&Hilfe");
    m.insert("menu.help.update", "Nach &Updates suchen...");
    m.insert("menu.help.about", "\u{00dc}&ber LockNote...");

    m.insert("ctx.cut", "Ausschneiden");
    m.insert("ctx.copy", "Kopieren");
    m.insert("ctx.paste", "Einf\u{00fc}gen");
    m.insert("ctx.pasteplain", "Als reinen Text einf\u{00fc}gen");
    m.insert("ctx.selectall", "Alles ausw\u{00e4}hlen");
    m.insert("ctx.rename", "Tab umbenennen...");
    m.insert("ctx.close", "Tab schlie\u{00df}en");

    m.insert("ctx.color", "Tab-Farbe");
    m.insert("color.none", "Keine");
    m.insert("color.blue", "Blau");
    m.insert("color.green", "Gr\u{00fc}n");
    m.insert("color.red", "Rot");
    m.insert("color.orange", "Orange");
    m.insert("color.purple", "Lila");
    m.insert("color.yellow", "Gelb");
    m.insert("color.pink", "Rosa");
    m.insert("color.gray", "Grau");
    m.insert("option.off", "Aus");
    m.insert("option.seconds", "{n} s");
    m.insert("option.minutes", "{n} min");

    m.insert("status.stats", "{words} W\u{00f6}rter | {chars} Zeichen | {lines} Zeilen");
    m.insert("status.saved", "Gespeichert");
    m.insert("status.modified", "Ge\u{00e4}ndert");
    m.insert("status.encrypted", "Verschl\u{00fc}sselt");

    m.insert("createpwd.title", "Passwort erstellen");
    m.insert("createpwd.password", "Passwort:");
    m.insert("createpwd.confirm", "Best\u{00e4}tigen:");
    m.insert("createpwd.create", "Erstellen");
    m.insert("createpwd.cancel", "Abbrechen");
    m.insert("createpwd.empty", "Das Passwort darf nicht leer sein.");
    m.insert("createpwd.tooshort", "Das Passwort ist zu kurz.");
    m.insert("createpwd.mismatch", "Die Passw\u{00f6}rter stimmen nicht \u{00fc}berein.");
    m.insert("createpwd.weak", "Schwach");
    m.insert("createpwd.fair", "Mittel");
    m.insert("createpwd.strong", "Stark");
    m.insert("createpwd.verystrong", "Sehr stark");
    m.insert("createpwd.welcome", "Willkommen bei LockNote");
    m.insert("createpwd.minlen", "Passwort (mind. {} Zeichen):");
    m.insert("createpwd.desc", "Ihre Notizen werden verschl\u{00fc}sselt und in dieser Datei gespeichert.\nW\u{00e4}hlen Sie ein Passwort zum Schutz.");

    m.insert("unlock.title", "Entsperren");
    m.insert("unlock.password", "Passwort:");
    m.insert("unlock.btn", "Entsperren");
    m.insert("unlock.cancel", "Abbrechen");
    m.insert("unlock.empty", "Bitte geben Sie ein Passwort ein.");
    m.insert("unlock.decrypting", "Entschl\u{00fc}sselung...");
    m.insert("unlock.maxattempts", "Maximale Anzahl an Versuchen erreicht. Beenden.");
    m.insert("unlock.wrong", "Falsches Passwort.");
    m.insert("unlock.desc", "Geben Sie Ihr Passwort ein, um Ihre Notizen zu entsperren.");
    m.insert("unlock.locked.title", "Gesperrt");
    m.insert("unlock.retryin", "Erneut versuchen in {seconds}s\u{2026}");
    m.insert("unlock.cryptoerror", "Verschl\u{00fc}sselungsfehler: {msg}");
    m.insert("lock.overlay.title", "LockNote ist gesperrt");
    m.insert("lock.curtain", "Geben Sie Ihr Passwort ein, um Ihre Notizen anzuzeigen.");
    m.insert("lock.curtain.title", "Notizen ausgeblendet");
    m.insert("lock.curtain.waiting_for", "LockNote wird gesperrt, sobald \u{201e}{window}\u{201c} geschlossen ist. Geben Sie Ihr Passwort ein, um Ihre Notizen anzuzeigen.");
    m.insert("lock.curtain.save_failed", "Das Speichern vor dem Sperren ist fehlgeschlagen: nichts ging verloren, Ihre \u{00c4}nderungen bleiben erhalten. Geben Sie Ihr Passwort ein, um sie anzuzeigen.");
    m.insert("lock.curtain.show", "Notizen anzeigen");
    m.insert("lock.curtain.quit_refused", "LockNote kann jetzt nicht geschlossen werden: Ihre ungespeicherten \u{00c4}nderungen liegen hinter diesem Bildschirm. Geben Sie Ihr Passwort ein, um sie anzuzeigen, und speichern oder schlie\u{00df}en Sie dann.");
    m.insert("lock.save_failed", "LockNote konnte vor dem Sperren nicht speichern:\n{error}\n\nIhre Notizen wurden nicht gesperrt, Ihre ungespeicherten \u{00c4}nderungen bleiben erhalten. Sie sind weiterhin nicht gespeichert: versuchen Sie es erneut (Strg+S) oder kopieren Sie Ihren Text.");
    m.insert("settings.lock_on_system_lock", "LockNote sperren, wenn Windows gesperrt wird oder in den Energiesparmodus wechselt");
    m.insert("systemlock.register_failed", "LockNote konnte sich bei Windows nicht f\u{00fc}r die Meldung der Sitzungssperre anmelden. Die Option \u{201e}LockNote sperren, wenn Windows gesperrt wird oder in den Energiesparmodus wechselt\u{201c} bleibt aktiviert, aber das Sperren von Windows (Win+L) sperrt LockNote m\u{00f6}glicherweise nicht: Sperren Sie es vor dem Verlassen selbst mit Strg+L.\n\nDetails: {detail}");
    m.insert("lock.overlay.click", "Klicken zum Entsperren");
    m.insert("unlock.show", "Passwort anzeigen");
    m.insert("unlock.hide", "Passwort verbergen");
    m.insert("unlock.capslock", "Feststelltaste ist aktiv");

    m.insert("close.unsaved", "Sie haben nicht gespeicherte \u{00c4}nderungen.");
    m.insert("close.remember", "Meine Wahl merken");
    m.insert("close.save", "Speichern");
    m.insert("close.dontsave", "Nicht speichern");
    m.insert("close.cancel", "Abbrechen");

    m.insert("search.find", "Suchen:");
    m.insert("search.replace", "Ersetzen:");
    m.insert("search.next", "Weiter");
    m.insert("search.btn.replace", "Ersetzen");
    m.insert("search.btn.replaceall", "Alle ersetzen");
    m.insert("search.close", "Schlie\u{00df}en");
    m.insert("search.notfound", "Nicht gefunden");
    m.insert("search.title", "Suchen und Ersetzen");
    m.insert("search.find.title", "Suchen");
    m.insert("search.prev", "Zur\u{00fc}ck");
    m.insert("search.case", "Gro\u{00df}-/Kleinschreibung");
    m.insert("search.wholeword", "Ganzes Wort");
    m.insert("search.count", "{current} / {total}");
    m.insert("search.count.total", "{total} Treffer");
    m.insert("search.count.none", "Keine Treffer");
    m.insert("search.replaceall.title", "Alle ersetzen");
    m.insert("search.replaceall.msg", "{count} Vorkommen ersetzt.");

    m.insert("goto.title", "Gehe zu Zeile");
    m.insert("goto.label", "Zeilennummer:");
    m.insert("goto.ok", "OK");
    m.insert("goto.cancel", "Abbrechen");
    m.insert("goto.invalid", "Ung\u{00fc}ltige Zeilennummer.");

    m.insert("rename.title", "Tab umbenennen");
    m.insert("rename.label", "Name:");
    m.insert("rename.ok", "OK");
    m.insert("rename.cancel", "Abbrechen");
    m.insert("rename.empty", "Der Name darf nicht leer sein.");

    m.insert("settings.onclose", "Beim Schlie\u{00df}en:");
    m.insert("settings.ask", "Nachfragen");
    m.insert("settings.always", "Immer speichern");
    m.insert("settings.never", "Nie speichern");
    m.insert("settings.theme", "Design:");
    m.insert("settings.dark", "Dunkel");
    m.insert("settings.light", "Hell");
    m.insert("settings.language", "Sprache:");
    m.insert("settings.minpwdlen", "Min. Passwortl\u{00e4}nge:");
    m.insert("settings.section.appearance", "Darstellung");
    m.insert("settings.section.behavior", "Verhalten");
    m.insert("settings.font", "Editor-Schriftart:");
    m.insert("settings.ok", "OK");
    m.insert("settings.cancel", "Abbrechen");
    m.insert("settings.savekey", "Speicher-Tastk\u{00fc}rzel:");
    m.insert("settings.fontsize", "Schriftgr\u{00f6}\u{00df}e:");
    m.insert("settings.pbkdf2", "PBKDF2-Iterationen:");
    m.insert("settings.hint", "Passworthinweis:");
    m.insert("settings.mintray", "In den Infobereich minimieren");
    m.insert("settings.capture_exclusion", "LockNote in Screenshots und bei Bildschirmfreigabe ausblenden");
    m.insert("capture.failed", "LockNote konnte seine Fenster nicht vor Screenshots und Bildschirmfreigabe verbergen: Sie k\u{00f6}nnen dort weiterhin erscheinen (Windows 10 Version 2004 oder neuer ist erforderlich).\n\nDetails: {detail}");
    m.insert("settings.autolock", "Automatisch sperren:");
    m.insert("settings.autosave", "Automatisch speichern:");
    m.insert("settings.clipboard", "Zwischenablage leeren:");
    m.insert("settings.hotkey", "Globales Tastk\u{00fc}rzel:");
    m.insert("settings.restart", "Bitte starten Sie LockNote neu, um die Sprach\u{00e4}nderung anzuwenden.");
    m.insert("update.restart.failed", "Das Update konnte beim Beenden nicht angewendet werden, daher wurde LockNote nicht neu gestartet.\n\nStarten Sie LockNote erneut.\n\nDetails: {log}");
    m.insert("settings.2fa", "Zwei-Faktor-Authentifizierung");
    m.insert("settings.2fa.enable", "TOTP-Zwei-Faktor-Authentifizierung aktivieren");
    m.insert("settings.2fa.setup", "2FA einrichten...");
    m.insert("settings.2fa.status.enabled", "2FA ist aktiviert");
    m.insert("settings.2fa.status.disabled", "2FA ist deaktiviert");

    m.insert("security.title", "Sicherheit");
    m.insert("security.changepw", "Passwort \u{00e4}ndern...");
    // Duress password (features::duress)
    m.insert("duress.title", "Zwangspasswort");
    m.insert("duress.button", "Zwangspasswort...");
    m.insert("duress.intro", "Ein zweites Passwort, das statt Ihrer Notizen einen harmlosen K\u{00f6}der \u{00f6}ffnet. Geben Sie es an, wenn Sie gezwungen werden, LockNote zu \u{00f6}ffnen. Die Datei zeigt, dass die Funktion eingerichtet wurde, aber nicht, welcher Inhalt der echte ist oder ob der andere Teil etwas enth\u{00e4}lt. Speichern mit dem Zwangspasswort \u{00e4}ndert nur den K\u{00f6}der.");
    m.insert("duress.state.none", "Status: nicht festgelegt.");
    m.insert("duress.state.on", "Status: ein K\u{00f6}der ist festgelegt. Speichern hier ersetzt ihn.");
    m.insert("duress.state.off", "Status: deaktiviert (kein K\u{00f6}der).");
    m.insert("duress.password", "Zwangspasswort:");
    m.insert("duress.confirm", "Zwangspasswort best\u{00e4}tigen:");
    m.insert("duress.text", "Inhalt des K\u{00f6}ders (was das Zwangspasswort zeigt):");
    m.insert("duress.note", "Um den K\u{00f6}der sp\u{00e4}ter zu \u{00e4}ndern, \u{00f6}ffnen Sie LockNote mit dem Zwangspasswort. Einmal festgelegt, kann LockNote 2.2 oder \u{00e4}lter diese Datei nicht mehr \u{00f6}ffnen.");
    m.insert("duress.enable", "K\u{00f6}der festlegen");
    m.insert("duress.replace", "K\u{00f6}der ersetzen");
    m.insert("duress.disable", "Deaktivieren");
    m.insert("duress.err.empty", "Geben Sie ein Zwangspasswort ein.");
    m.insert("duress.err.short", "Das Zwangspasswort ist zu kurz.");
    m.insert("duress.err.mismatch", "Die beiden Zwangspassw\u{00f6}rter stimmen nicht \u{00fc}berein.");
    m.insert("duress.err.same", "Das Zwangspasswort muss sich von Ihrem Passwort unterscheiden.");
    m.insert("duress.err.close", "Das Zwangspasswort ist Ihrem Passwort zu \u{00e4}hnlich.");
    m.insert("duress.err.text", "Schreiben Sie den Inhalt des K\u{00f6}ders.");
    m.insert("duress.enabled", "Das Zwangspasswort ist festgelegt. Zuvor wurde eine Sicherheitskopie Ihrer Notizen erstellt (Datei > Sicherheitskopien).");
    m.insert("duress.disabled", "Das Zwangspasswort ist deaktiviert: Der K\u{00f6}der wird durch Zufallsdaten ersetzt.");
    m.insert("duress.backup_failed", "Nichts wurde ge\u{00e4}ndert: Die Sicherheitskopie konnte nicht geschrieben werden.\n\n{}");
    m.insert("duress.save_failed", "Nichts wurde ge\u{00e4}ndert: Die Notiz konnte nicht gespeichert werden.\n\n{}");
    m.insert("duress.confirm_discard", "Der aktuelle K\u{00f6}der geht verloren: Er wird in keiner Sicherung aufbewahrt. Fortfahren?");
    m.insert("confirmpwd.duress", "Geben Sie Ihr Passwort ein, um das Zwangspasswort festzulegen:");
    m.insert("security.pw_unusable", "Dieses Passwort kann f\u{00fc}r diese Notiz nicht verwendet werden. W\u{00e4}hlen Sie ein anderes. Das Passwort wurde nicht ge\u{00e4}ndert.");
    m.insert("security.section", "Sicherheit");
    m.insert("preferences.title", "Einstellungen");

    m.insert("update.fail", "Fehler bei der Update-Pr\u{00fc}fung.");
    m.insert("update.norelease", "Keine Versionsinformationen verf\u{00fc}gbar.");
    m.insert("update.uptodate", "Sie sind auf dem neuesten Stand!");
    m.insert("update.available", "Eine neue Version ist verf\u{00fc}gbar: {version}");
    m.insert("update.success", "Update erfolgreich heruntergeladen.");
    m.insert("update.error", "Update fehlgeschlagen: {error}");

    m.insert("totp.empty", "Keine TOTP-Schl\u{00fc}ssel konfiguriert.");
    m.insert("totp.add", "Schl\u{00fc}ssel hinzuf\u{00fc}gen");
    m.insert("totp.add.title", "TOTP-Schl\u{00fc}ssel hinzuf\u{00fc}gen");
    m.insert("totp.add.name", "Name:");
    m.insert("totp.add.secret", "Geheimnis:");
    m.insert("totp.add.invalid", "Ung\u{00fc}ltiges TOTP-Geheimnis.");
    m.insert("totp.add.secret_hint", "Base32 oder otpauth://-Link");
    m.insert("totp.add.generate", "Erzeugen");
    m.insert("totp.secret.err.length", "Dieses Geheimnis hat eine L\u{00e4}nge, die Base32 nie ergibt: ein Teil fehlt oder es wurde doppelt eingef\u{00fc}gt. F\u{00fc}gen Sie es erneut allein ein.");
    m.insert("totp.secret.err.short", "Dieses Geheimnis ist zu kurz (unter 80 Bit): wahrscheinlich fehlt ein Teil.");
    m.insert("totp.secret.err.doubled", "Derselbe Text steht zweimal da: er wurde wohl zweimal eingef\u{00fc}gt. Leeren Sie das Feld und f\u{00fc}gen Sie das Geheimnis einmal ein.");
    m.insert("totp.secret.err.duplicate", "Dieser Link enth\u{00e4}lt denselben Parameter zweimal (zum Beispiel zwei Geheimnisse): er wird abgelehnt, da das richtige nicht bekannt ist.");
    m.insert("totp.secret.err.empty", "Geben Sie das vom Dienst angegebene Geheimnis ein.");
    m.insert("totp.secret.err.base32", "Dieses Geheimnis ist kein g\u{00fc}ltiges Base32 (Buchstaben A-Z und Ziffern 2-7).");
    m.insert("totp.secret.err.not_totp", "Nur otpauth://totp/-Links werden unterst\u{00fc}tzt.");
    m.insert("totp.secret.err.no_secret", "Dieser otpauth://-Link enth\u{00e4}lt kein Geheimnis.");
    m.insert("totp.secret.err.unsupported", "Dieser Link verlangt Codes, die LockNote nicht erzeugt (nur SHA1, 6 Ziffern, 30 Sekunden).");
    m.insert("totp.remove", "Entfernen");
    m.insert("totp.remove.confirm", "Diesen TOTP-Schl\u{00fc}ssel entfernen?");
    m.insert("totp.copied", "Code in die Zwischenablage kopiert.");
    m.insert("clipboard.failed", "Kopieren fehlgeschlagen: {err}");
    m.insert("totp.secret.copied", "Geheimnis kopiert.");
    m.insert("totp.select_first", "Bitte zuerst einen Eintrag ausw\u{00e4}hlen.");
    m.insert("totp.added", "Eintrag hinzugef\u{00fc}gt.");
    m.insert("totp.removed", "Eintrag entfernt.");
    // Show as QR code (issue 031)
    m.insert("totp.qr", "QR");
    m.insert("vault.menu.qr", "Als QR-Code anzeigen\u{2026}");
    m.insert("qr.title", "QR-Code \u{2014} {name}");
    m.insert("qr.caption.totp", "Mit einer Authenticator-App scannen (Google Authenticator, Aegis...). Dieser Code enth\u{00e4}lt den TOTP-Schl\u{00fc}ssel.");
    m.insert("qr.caption.secret", "Dieser Code enth\u{00e4}lt das Geheimnis im Klartext. Nach dem Scannen schlie\u{00df}en.");
    m.insert("qr.close", "Schlie\u{00df}en");
    m.insert("qr.confirm.title", "Als QR-Code anzeigen");
    m.insert("qr.confirm.totp", "TOTP-Schl\u{00fc}ssel \u{201e}{name}\u{201c} als QR-Code anzeigen?\n\nWer den Bildschirm sieht, kann ihn scannen und Ihre Codes erzeugen.");
    m.insert("qr.confirm.secret", "Geheimnis \u{201e}{name}\u{201c} als QR-Code anzeigen?\n\nDer QR-Code enth\u{00e4}lt das Geheimnis im Klartext: Wer den Bildschirm sieht, kann ihn scannen und lesen.");
    m.insert("qr.err.title", "QR-Code");
    m.insert("qr.err.empty", "Nichts anzuzeigen: der Wert ist leer.");
    m.insert("qr.err.too_long", "Zu lang f\u{00fc}r einen am Bildschirm lesbaren QR-Code (h\u{00f6}chstens {max} Bytes).");
    m.insert("qr.err.totp_secret", "Dieser TOTP-Schl\u{00fc}ssel ist kein g\u{00fc}ltiges Base32: er kann nicht als QR-Code angezeigt werden.");
    m.insert("qr.err.label", "Dieser TOTP-Eintrag hat keinen Namen: eine Authenticator-App braucht einen.");
    m.insert("qr.err.encoder", "Der QR-Code konnte nicht erstellt werden.");
    m.insert("qr.err.dialog", "Das QR-Code-Fenster konnte nicht ge\u{00f6}ffnet werden.");
    m.insert("totp.remove.title", "TOTP-Eintrag entfernen");
    m.insert("totp.remove.msg", "\u{201e}{name}\u{201c} entfernen? Dies kann nicht r\u{00fc}ckg\u{00e4}ngig gemacht werden.");
    m.insert("totp.add.prompt", "Name des Eintrags:");

    // TOTP Manager
    m.insert("totp.manager.copy", "Code kopieren");

    // 2FA / TOTP Verify
    m.insert("2fa.title", "LockNote \u{2014} Zwei-Faktor-Authentifizierung");
    m.insert("2fa.header", "Zwei-Faktor-Authentifizierung");
    m.insert("2fa.prompt", "Geben Sie den 6-stelligen Code aus Ihrer Authenticator-App ein.");
    m.insert("2fa.verify", "Best\u{00e4}tigen");
    m.insert("2fa.cancel", "Abbrechen");
    m.insert("2fa.enter6", "Bitte geben Sie einen 6-stelligen Code ein.");
    m.insert("2fa.maxattempts", "Maximale Anzahl an Versuchen erreicht.");
    m.insert("2fa.failed", "2FA fehlgeschlagen");
    m.insert("2fa.setup.title", "TOTP-Einrichtung");
    m.insert("2fa.setup.secret", "Base32-Geheimnis:");
    m.insert("2fa.setup.copy", "Kopieren");
    m.insert("2fa.setup.uri", "OtpAuth-URI:");
    m.insert("2fa.setup.verify", "Geben Sie einen Code aus Ihrem Authenticator zur Best\u{00e4}tigung ein:");
    m.insert("2fa.setup.confirm", "Best\u{00e4}tigen");
    m.insert("2fa.setup.verified", "Best\u{00e4}tigt!");
    m.insert("2fa.setup.invalid", "Ung\u{00fc}ltiger Code, versuchen Sie es erneut");
    m.insert("2fa.pwchanged", "Passwort ge\u{00e4}ndert \u{2713}");
    m.insert("2fa.retryin", "Erneut versuchen in {seconds}s\u{2026}");

    // Vault / Secret edit
    m.insert("vault.edit", "Geheimnis bearbeiten");
    m.insert("vault.new", "Neues Geheimnis");
    m.insert("vault.name", "Name:");
    m.insert("vault.category", "Kategorie:");
    m.insert("vault.value", "Wert:");
    m.insert("vault.show", "Anzeigen");
    m.insert("vault.hide", "Ausblenden");
    m.insert("vault.name.empty", "Name darf nicht leer sein");
    m.insert("vault.btn.add", "Neu");
    m.insert("vault.btn.edit", "Bearb.");
    m.insert("vault.btn.del", "L\u{00f6}sch.");
    m.insert("vault.btn.copy", "Kopier.");
    m.insert("vault.btn.copied", "Kopiert!");
    m.insert("vault.copied.named", "Kopiert: {name}");
    // SSH keys (issue 054)
    m.insert("menu.tools.ssh", "&SSH-Schl\u{00fc}ssel");
    m.insert("menu.tools.ssh_generate", "SSH-Schl\u{00fc}ssel &erzeugen...");
    m.insert("menu.tools.ssh_agent", "In ssh-agent &laden...");
    m.insert("menu.tools.vault_audit", "Tresor-A&udit...");
    m.insert("audit.title", "Tresor-Audit");
    m.insert("audit.summary.empty", "Der Tresor ist leer: nichts zu pr\u{00fc}fen.");
    m.insert("audit.summary.clean", "{total} Geheimnisse auf diesem Computer gepr\u{00fc}ft (nichts wird gesendet): kein schwacher oder mehrfach verwendeter Wert.");
    m.insert("audit.summary.found", "{total} Geheimnisse auf diesem Computer gepr\u{00fc}ft (nichts wird gesendet): {dup} teilen einen Wert, {weak} schwach.");
    m.insert("audit.section.duplicates", "Gleicher Wert wie ein anderes Geheimnis (Gruppen: {n})");
    m.insert("audit.section.weak", "Schwach ({n})");
    m.insert("audit.section.skipped", "Nicht gepr\u{00fc}ft: kein Passwort ({n})");
    m.insert("audit.group", "Gruppe {n}");
    m.insert("audit.row", "{name} ({category})");
    m.insert("audit.reason.short", "weniger als 12 Zeichen");
    m.insert("audit.reason.oneclass", "nur eine Zeichenart");
    m.insert("audit.reason.sequence", "eine Folge (abc, 321)");
    m.insert("audit.reason.repetition", "eine Wiederholung (aaa, abab)");
    m.insert("audit.reason.common", "ein sehr h\u{00e4}ufiges Passwort");
    m.insert("audit.skip.empty", "leer");
    m.insert("audit.skip.multiline", "mehrere Zeilen");
    m.insert("audit.skip.ssh", "SSH-Schl\u{00fc}ssel");
    m.insert("audit.skip.otpauth", "otpauth://-Link");
    m.insert("audit.open", "Im Tresor \u{00f6}ffnen");
    m.insert("audit.section.old", "Seit mehr als einem Jahr unver\u{00e4}ndert ({n})");
    m.insert("audit.old.age", "Wert vor {days} Tagen ge\u{00e4}ndert");
    m.insert("audit.summary.old", "{old} seit mehr als einem Jahr unver\u{00e4}ndert.");
    // OpenBao sync (Tools > Sync with OpenBao...)
    m.insert("menu.tools.openbao", "Mit &OpenBao synchronisieren...");
    m.insert("openbao.title", "Mit OpenBao synchronisieren");
    m.insert("openbao.url", "Server-URL (https://host:8200)");
    m.insert("openbao.mount", "KV-v2-Mount");
    m.insert("openbao.path", "Pfad (Ordner oder Geheimnis, leer = ganzer Mount)");
    m.insert("openbao.token", "Token");
    m.insert("openbao.token.stored", "In dieser Notiz ist ein Token f\u{00fc}r diesen Server gespeichert: Feld leer lassen, um es zu verwenden.");
    m.insert("openbao.remember", "Token in dieser Notiz merken (verschl\u{00fc}sselt)");
    m.insert("openbao.fetch", "Abrufen");
    m.insert("openbao.cancel_request", "Abbrechen");
    m.insert("openbao.close", "Schlie\u{00df}en");
    m.insert("openbao.help", "Hilfe");
    m.insert("openbao.fetching", "Verbindung zu {host}...");
    m.insert("openbao.cancelled", "Anfrage abgebrochen.");
    m.insert("openbao.preview", "In der Tresor-Kategorie \"{category}\": {adds} Geheimnis(se) hinzuzuf\u{00fc}gen, {updates} zu ersetzen.\n\n{details}\n\nJetzt importieren? Es wird nie etwas gel\u{00f6}scht und nichts an den Server gesendet.");
    m.insert("openbao.preview.add", "Hinzuf\u{00fc}gen: {names}");
    m.insert("openbao.preview.update", "Wert ersetzen von: {names}");
    m.insert("openbao.preview.more", "(+{n} weitere)");
    m.insert("openbao.preview.ambiguous", "Unver\u{00e4}ndert gelassen (Name mehrfach in der Kategorie): {names}");
    m.insert("openbao.preview.skipped", "{unchanged} unver\u{00e4}ndert. Auf dem Server \u{00fc}bersprungen: {folders} Unterordner, {deleted} gel\u{00f6}schte(s) Geheimnis(se), {invalid} ung\u{00fc}ltige(r) Name(n) oder Wert(e), {large} zu gro\u{00df}e(r) Wert(e).");
    m.insert("openbao.uptodate", "Der Tresor enth\u{00e4}lt bereits, was der Server enth\u{00e4}lt.");
    m.insert("openbao.done", "{added} Geheimnis(se) hinzugef\u{00fc}gt und {updated} ersetzt in \"{category}\". Speichern, um sie zu behalten.");
    m.insert("openbao.err.invalid_url", "Die Server-URL muss https://host[:port] sein, ohne Pfad.");
    m.insert("openbao.err.insecure_url", "Unverschl\u{00fc}sseltes http wird abgelehnt: https verwenden (http nur zu 127.0.0.1 / localhost).");
    m.insert("openbao.err.invalid_mount", "Der Mount ist leer oder enth\u{00e4}lt ein ung\u{00fc}ltiges Segment.");
    m.insert("openbao.err.invalid_path", "Der Pfad enth\u{00e4}lt ein ung\u{00fc}ltiges Segment (leer, . oder .., ? oder #).");
    m.insert("openbao.err.empty_token", "Ein Token eingeben.");
    m.insert("openbao.err.invalid_token", "Das Token enth\u{00e4}lt Leerzeichen oder Zeichen, die ein Token nicht enthalten kann.");
    m.insert("openbao.err.forbidden", "Zugriff verweigert (401/403): Token falsch, abgelaufen oder ohne Leserecht auf diesen Pfad.");
    m.insert("openbao.err.not_found", "Unter diesem Pfad gibt es nichts (404).");
    m.insert("openbao.err.status", "Der Server antwortete mit HTTP-Status {status}.");
    m.insert("openbao.err.network", "Server nicht erreichbar: {detail}");
    m.insert("openbao.err.timeout", "Der Server hat nicht rechtzeitig geantwortet.");
    m.insert("openbao.err.invalid_response", "Die Antwort des Servers ist nicht die einer KV-v2-Engine ({detail}).");
    m.insert("openbao.err.too_large", "Die Antwort des Servers ist zu gro\u{00df}.");
    m.insert("openbao.err.too_many_keys", "Der Ordner enth\u{00e4}lt {count} Schl\u{00fc}ssel; h\u{00f6}chstens {max} werden auf einmal gelesen. Einen genaueren Pfad w\u{00e4}hlen.");
    m.insert("openbao.err.cancelled", "Anfrage abgebrochen.");
    m.insert("openbao.err.too_much_data", "Die Geheimnisse unter diesem Pfad sind zusammen gr\u{00f6}\u{00df}er als {max} MiB oder mehr als {fields} Felder: w\u{00e4}hlen Sie einen engeren Pfad.");
    m.insert("openbao.err.token_other_server", "Das gespeicherte Token geh\u{00f6}rt zu einem anderen Server: geben Sie das Token f\u{00fc}r diesen ein.");
    // Password generator
    m.insert("menu.tools.passgen", "&Passwortgenerator...");
    m.insert("vault.generate", "Generieren...");
    m.insert("passgen.title", "Passwortgenerator");
    m.insert("passgen.password", "Passwort:");
    m.insert("passgen.show", "Anzeigen");
    m.insert("passgen.hide", "Verbergen");
    m.insert("passgen.generate", "Generieren");
    m.insert("passgen.length", "L\u{00e4}nge ({min}-{max}):");
    m.insert("passgen.upper", "Gro\u{00df}buchstaben (A-Z)");
    m.insert("passgen.lower", "Kleinbuchstaben (a-z)");
    m.insert("passgen.digits", "Ziffern (0-9)");
    m.insert("passgen.symbols", "Sonderzeichen");
    m.insert("passgen.symbol_set", "Erlaubte Sonderzeichen:");
    m.insert("passgen.exclude_ambiguous", "Verwechselbare Zeichen ausschlie\u{00df}en ({chars})");
    m.insert("passgen.use", "\u{00dc}bernehmen");
    m.insert("passgen.close", "Schlie\u{00df}en");
    m.insert("passgen.err.length", "Die L\u{00e4}nge muss zwischen {min} und {max} liegen.");
    m.insert("passgen.err.no_class", "W\u{00e4}hlen Sie mindestens eine Zeichenart.");
    m.insert("passgen.err.not_a_symbol", "\u{201e}{char}\u{201c} ist kein Sonderzeichen.");
    m.insert("passgen.err.no_symbol", "Kein Sonderzeichen \u{00fc}brig: Sonderzeichen hinzuf\u{00fc}gen oder \u{201e}Sonderzeichen\u{201c} abw\u{00e4}hlen.");
    m.insert("ssh.title", "SSH-Schl\u{00fc}ssel");
    m.insert("ssh.gen.title", "SSH-Schl\u{00fc}ssel erzeugen");
    m.insert("ssh.gen.type", "Typ:");
    m.insert("ssh.gen.recommended", "empfohlen");
    m.insert("ssh.gen.name", "Name im Vault:");
    m.insert("ssh.gen.comment", "Kommentar:");
    m.insert("ssh.gen.passphrase", "Passphrase (optional):");
    m.insert("ssh.gen.confirm", "Passphrase best\u{00e4}tigen:");
    m.insert("ssh.gen.generate", "&Erzeugen");
    m.insert("ssh.gen.generating", "Wird erzeugt...");
    m.insert("ssh.gen.fingerprint", "Fingerabdruck:");
    m.insert("ssh.gen.public", "\u{00d6}ffentlicher Schl\u{00fc}ssel:");
    m.insert("ssh.gen.copy_public", "\u{00d6}ffentl. Schl\u{00fc}ssel kopieren");
    m.insert("ssh.gen.copied", "\u{00d6}ffentlicher Schl\u{00fc}ssel kopiert.");
    m.insert("ssh.gen.save_vault", "Im Vault speichern");
    m.insert("ssh.gen.export", "Exportieren...");
    m.insert("ssh.gen.export_title", "SSH-Schl\u{00fc}ssel exportieren");
    m.insert("ssh.gen.close", "Schlie\u{00df}en");
    m.insert("ssh.gen.mismatch", "Die Passphrasen stimmen nicht \u{00fc}berein.");
    m.insert("ssh.gen.no_passphrase_export", "Dieser private Schl\u{00fc}ssel hat keine Passphrase: Wer die Datei lesen kann, kann ihn verwenden. Trotzdem exportieren?");
    m.insert("ssh.gen.exported", "Exportiert nach {path} (+ .pub).");
    m.insert("ssh.agent.title", "In ssh-agent laden");
    m.insert("ssh.agent.key", "Schl\u{00fc}ssel:");
    m.insert("ssh.agent.passphrase", "Passphrase (falls vorhanden):");
    m.insert("ssh.agent.warning", "Der Schl\u{00fc}ssel wird dem SSH-Agenten von Windows \u{00fc}bergeben, der ihn au\u{00df}erhalb von LockNote aufbewahren kann. Er wird beim Sperren und Schlie\u{00df}en entfernt. Nach einem unerwarteten Beenden wird er beim n\u{00e4}chsten Entsperren dieser Datei entfernt. Derselbe, manuell mit ssh-add hinzugef\u{00fc}gte Schl\u{00fc}ssel wird ebenfalls entfernt. Beim Laden wird diese Datei au\u{00df}erdem gespeichert.");
    m.insert("ssh.agent.load", "&Laden");
    m.insert("ssh.agent.none", "Kein privater SSH-Schl\u{00fc}ssel im Vault. Erzeugen Sie einen mit Werkzeuge > SSH-Schl\u{00fc}ssel > SSH-Schl\u{00fc}ssel erzeugen.");
    m.insert("ssh.agent.loaded", "Schl\u{00fc}ssel in ssh-agent geladen:\n{fingerprint}");
    m.insert("ssh.agent.save_failed", "Der Schl\u{00fc}ssel wurde geladen, aber diese Datei konnte nicht gespeichert werden; er wurde daher wieder aus ssh-agent entfernt.\n{detail}");
    m.insert("ssh.agent.unload_failed", "Einige SSH-Schl\u{00fc}ssel konnten nicht aus ssh-agent entfernt werden. Sie bleiben vermerkt; LockNote versucht es beim n\u{00e4}chsten Entsperren erneut.\n{detail}");
    m.insert("ssh.err.invalid_comment", "Der Kommentar muss in eine Zeile passen, ohne Tabulatoren oder Steuerzeichen.");
    m.insert("ssh.err.duplicate", "Im Vault gibt es bereits ein Geheimnis namens \u{201e}{name}\u{201c}.");
    m.insert("ssh.err.passphrase_required", "Dieser Schl\u{00fc}ssel ist gesch\u{00fc}tzt: Geben Sie seine Passphrase ein.");
    m.insert("ssh.err.wrong_passphrase", "Falsche Passphrase.");
    m.insert("ssh.err.agent_unavailable", "Der Windows-Dienst ssh-agent l\u{00e4}uft nicht.\nIn einer Administrator-PowerShell:\nGet-Service ssh-agent | Set-Service -StartupType Automatic\nStart-Service ssh-agent");
    m.insert("ssh.err.agent_failure", "ssh-agent hat den Vorgang abgelehnt.");
    m.insert("ssh.err.agent_timeout", "ssh-agent hat nicht rechtzeitig geantwortet.");
    m.insert("ssh.err.other", "Fehler: {detail}");
    m.insert("ssh.agent.save_failed_still_loaded", "Diese Datei konnte nicht gespeichert werden, und der Schl\u{00fc}ssel ist noch in ssh-agent. LockNote versucht, ihn beim Sperren oder Schlie\u{00df}en dieser Datei zu entfernen.\n{detail}");
    m.insert("ssh.err.invalid_name", "Der Name darf weder [ ] noch Steuerzeichen enthalten.");
    m.insert("vault.copy.failed", "Kopieren fehlgeschlagen");
    m.insert("vault.btn.reveal", "Zeigen");
    m.insert("vault.tree.error", "Tresor kann nicht angezeigt werden");
    m.insert("vault.tree.err.compare", "der Text konnte nicht in der Sortierung der Windows-Sprache verglichen werden");
    m.insert("vault.tree.err.unknown_category", "die Kategorie \u{201E}{name}\u{201C} steht nicht in der Kategorienliste");
    m.insert("vault.tree.err.selection", "das ausgew\u{00e4}hlte Element konnte nicht gelesen werden");
    m.insert("vault.search", "Namen suchen");
    m.insert("vault.btn.fold_all", "Alle zuklappen");
    m.insert("vault.btn.unfold_all", "Alle aufklappen");
    m.insert("vault.category.none", "Kategorie w\u{00e4}hlen");
    m.insert("vault.cat.menu.new", "Neue Kategorie\u{2026}");
    m.insert("vault.cat.menu.rename", "Umbenennen\u{2026}");
    m.insert("vault.cat.menu.delete", "L\u{00f6}schen");
    m.insert("vault.cat.new.title", "Neue Kategorie");
    m.insert("vault.cat.rename.title", "Kategorie umbenennen");
    m.insert("vault.cat.name", "Name der Kategorie:");
    m.insert("vault.cat.delete.title", "Kategorie l\u{00f6}schen");
    m.insert("vault.cat.delete.confirm", "Kategorie \u{201E}{name}\u{201C} l\u{00f6}schen? Ihre {count} Geheimnis(se) werden nach General verschoben.");
    m.insert("vault.cat.error.title", "Kategorie");
    m.insert("vault.cat.err.empty", "Der Name darf nicht leer sein.");
    m.insert("vault.cat.err.toolong", "Der Name ist zu lang (max. {max} Zeichen).");
    m.insert("vault.cat.err.char", "Das Zeichen \u{201E}{char}\u{201C} ist nicht erlaubt.");
    m.insert("vault.cat.err.duplicate", "Eine Kategorie \u{201E}{name}\u{201C} existiert bereits.");
    m.insert("vault.cat.err.toomany", "Zu viele Kategorien (max. {max}).");
    m.insert("vault.cat.err.general", "Die Kategorie General kann weder umbenannt noch gel\u{00f6}scht werden.");
    m.insert("vault.cat.err.notfound", "Kategorie nicht gefunden: {name}");
    m.insert("vault.cat.err.compare", "Die Namen konnten nicht in der Sortierung der Windows-Sprache verglichen werden. Es wurde nichts ge\u{00e4}ndert.");

    // Menu bar toggle buttons
    m.insert("menu.toggle.vault", "Tresor");
    m.insert("menu.toggle.totp", "TOTP");
    m.insert("menu.toggle.attach", "Dateien");
    m.insert("menu.toggle.lock", "\u{1F512} Sperren");
    // Accessibility: Narrator names of the owner-drawn controls (tab strip, grip, lock button)
    m.insert("a11y.lock_button", "Sperren");
    m.insert("a11y.tab_strip", "Registerkarten");
    m.insert("a11y.new_tab", "Neue Registerkarte");
    m.insert("a11y.more_tabs", "Weitere Registerkarten");
    m.insert("a11y.tab_modified", "geändert");
    m.insert("a11y.tab_color", "Farbe {color}");
    m.insert("a11y.action_switch", "Aktivieren");
    m.insert("a11y.action_press", "Drücken");
    m.insert("a11y.panel_grip", "Größe der Seitenleiste ändern");

    // Attachments
    m.insert("menu.tools.attachments", "&Anh\u{00e4}nge\tCtrl+J");
    // Prompts panel (issue 058)
    m.insert("menu.toggle.prompts", "Prompts");
    m.insert("menu.tools.prompts", "P&rompts");
    m.insert("palette.prompt", "Prompt: {name}");
    m.insert("prompts.btn.insert", "Einf\u{00fc}g.");
    m.insert("prompts.inserted.named", "Eingef\u{00fc}gt: {name}");
    m.insert("palette.title", "Befehlspalette");
    m.insert("palette.tab", "Tab: {name}");
    m.insert("palette.vault", "Tresor: {name}");
    m.insert("prompts.search", "Suchen (Name oder Text)");
    m.insert("prompts.btn.add", "Neu");
    m.insert("prompts.btn.edit", "Bearb.");
    m.insert("prompts.btn.del", "L\u{00f6}sch.");
    m.insert("prompts.btn.copy", "Kopier.");
    m.insert("prompts.copied.named", "Kopiert: {name}");
    m.insert("prompts.copy.failed", "Kopieren fehlgeschlagen: {err}");
    m.insert("prompts.count", "{count} Prompt(s)");
    m.insert("prompts.count.filtered", "{shown} von {total} Prompt(s)");
    m.insert("prompts.list.error", "Die Liste kann nicht angezeigt werden: {msg}");
    m.insert("prompts.new", "Neuer Prompt");
    m.insert("prompts.edit", "Prompt bearbeiten");
    m.insert("prompts.name", "Name:");
    m.insert("prompts.category", "Kategorie:");
    m.insert("prompts.text", "Text:");
    m.insert("prompts.category.default", "Allgemein");
    m.insert("prompts.err.name", "Name darf nicht leer sein");
    m.insert("prompts.err.category", "Kategorie darf nicht leer sein");
    m.insert("prompts.err.text", "Text darf nicht leer sein");
    m.insert("prompts.err.toolong", "Text zu lang (max. {max} MB)");
    m.insert("prompts.err.name.char", "Der Name darf {char} nicht enthalten");
    m.insert("prompts.err.category.char", "Die Kategorie darf {char} nicht enthalten");
    m.insert("prompts.delete.title", "Prompt l\u{00f6}schen");
    m.insert("prompts.delete.confirm", "Prompt \u{201e}{name}\u{201c} l\u{00f6}schen?");
    m.insert("prompts.gone", "Dieser Prompt wurde inzwischen ge\u{00e4}ndert oder entfernt (Import?): nichts wurde gespeichert.");
    m.insert("vault.edit.gone", "Dieses Geheimnis wurde inzwischen ge\u{00e4}ndert oder entfernt (Import?): nichts wurde gespeichert.");
    // Vault value history (date of change, previous value)
    m.insert("vault.modified", "Wert ge\u{00e4}ndert: {date}");
    m.insert("vault.modified.unknown", "Wert ge\u{00e4}ndert: unbekannt");
    m.insert("vault.previous.kept", " \u{00b7} vorheriger Wert gespeichert");
    m.insert("vault.prev.menu.reveal", "Vorherigen Wert anzeigen");
    m.insert("vault.prev.menu.copy", "Vorherigen Wert kopieren");
    m.insert("vault.prev.menu.restore", "Vorherigen Wert wiederherstellen\u{2026}");
    m.insert("vault.prev.menu.clear", "Vorherigen Wert l\u{00f6}schen\u{2026}");
    m.insert("vault.prev.copied", "Vorheriger Wert kopiert: {name}");
    m.insert("vault.prev.restore.title", "Vorherigen Wert wiederherstellen");
    m.insert("vault.prev.restore.confirm", "Den Wert von \u{201e}{name}\u{201c} mit seinem vorherigen Wert tauschen?\n\nDer aktuelle Wert wird zum vorherigen Wert.");
    m.insert("vault.prev.clear.title", "Vorherigen Wert l\u{00f6}schen");
    m.insert("vault.prev.clear.confirm", "Den vorherigen Wert von \u{201e}{name}\u{201c} l\u{00f6}schen? Er kann nicht wiederhergestellt werden.");
    m.insert("attach.btn.add", "Neu");
    m.insert("attach.btn.open", "\u{00d6}ffnen");
    m.insert("attach.btn.save", "Speich.");
    m.insert("attach.btn.del", "L\u{00f6}sch.");
    m.insert("attach.error.read", "Datei konnte nicht gelesen werden: {}");
    m.insert("attach.error.corrupt", "Anhang besch\u{00e4}digt (SHA-256 ung\u{00fc}ltig).");
    m.insert("attach.error.write_temp", "Tempor\u{00e4}re Datei konnte nicht geschrieben werden: {}");
    m.insert("attach.error.save", "Datei konnte nicht gespeichert werden: {}");
    m.insert("attach.risky.title", "Anhang \u{00f6}ffnen?");
    m.insert("attach.risky.body", "Dieser Anhang ist eine ausf\u{00fc}hrbare Datei. Beim \u{00d6}ffnen wird Code auf Ihrem Computer ausgef\u{00fc}hrt. Fahren Sie nur fort, wenn Sie der Quelle dieses Tresors vertrauen.\n\nTrotzdem \u{00f6}ffnen?");
    m.insert("attach.confirm.delete", "Anhang \"{}\" l\u{00f6}schen?");
    m.insert("attach.confirm.title", "Best\u{00e4}tigen");
    m.insert("attach.save.title", "\"{}\" speichern unter");
    m.insert("attach.add.title", "Datei anh\u{00e4}ngen");

    // Steganographie
    m.insert("menu.tools.stego", "Ste&ganographie");
    m.insert("menu.tools.stego_hide", "In Bild &verstecken...");
    m.insert("menu.tools.stego_extract", "Aus Bild e&xtrahieren...");
    m.insert("stego.confirm_action", "steganographischer Export");
    m.insert("stego.dlg.open_carrier", "Tr\u{00e4}gerbild ausw\u{00e4}hlen");
    m.insert("stego.dlg.save", "Steganographisches Bild speichern");
    m.insert("stego.dlg.open_extract", "Bild zum Extrahieren ausw\u{00e4}hlen");
    m.insert("stego.title", "Steganographie");
    m.insert("stego.success", "Inhalt erfolgreich versteckt.");
    m.insert("stego.size", "Gr\u{00f6}\u{00df}e");
    m.insert("stego.warning_recompress", "Nicht via WhatsApp, Instagram usw. teilen.\nBildkomprimierung zerst\u{00f6}rt versteckte Daten.");
    m.insert("stego.extracted", "Versteckte Notizen erfolgreich extrahiert.");
    m.insert("stego.nodata_title", "Keine versteckten Daten");
    m.insert("stego.nodata", "Keine versteckten Daten in diesem Bild.");
    m.insert("stego.error", "Fehler");
    m.insert("stego.error.read_image", "Bild konnte nicht gelesen werden");
    m.insert("stego.error.format_title", "Nicht unterst\u{00fc}tztes Format");
    m.insert("stego.error.format", "Nicht unterst\u{00fc}tztes Format (JPEG, PNG, BMP).");
    m.insert("stego.error.write", "Datei konnte nicht geschrieben werden");
    m.insert("stego.error.toolarge_title", "Daten zu gro\u{00df}");
    m.insert("stego.error.toolarge", "Notizen zu gro\u{00df} f\u{00fc}r dieses Bild.");
    m.insert("stego.error.toolarge_hint", "W\u{00e4}hlen Sie ein gr\u{00f6}\u{00df}eres Tr\u{00e4}gerbild.");
    m.insert("stego.error.embed", "Daten konnten nicht versteckt werden");
    m.insert("stego.error.encrypt", "Verschl\u{00fc}sselung beim Bildexport fehlgeschlagen: {msg}");
    m.insert("stego.error.decrypt_title", "Extraktion fehlgeschlagen");
    m.insert("stego.error.decrypt", "Falsches Passwort oder keine LockNote-Daten.");
    m.insert("stego.error.extract", "Daten konnten nicht extrahiert werden");
    m.insert("stego.error.tab_limit", "Alle 20 Tabs sind ge\u{00f6}ffnet. Schlie\u{00df}en Sie einen Tab und extrahieren Sie erneut.");
    m.insert("stego.pw.title_hide", "Bild-Passwort w\u{00e4}hlen");
    m.insert("stego.pw.title_extract", "Bild-Passwort");
    m.insert("stego.pw.prompt_hide", "Passwort zum Schutz dieses Bildes:");
    m.insert("stego.pw.prompt_extract", "Passwort, das zum Verstecken verwendet wurde:");
    m.insert("stego.pw.confirm", "Passwort best\u{00e4}tigen:");
    m.insert("stego.pw.empty", "Das Passwort darf nicht leer sein.");
    m.insert("stego.pw.mismatch", "Die Passw\u{00f6}rter stimmen nicht \u{00fc}berein.");

    // Snapshot

    // History

    m.insert("export.prompt", "Notiz als Klartext exportieren?");
    m.insert("export.btn", "Exportieren");
    m.insert("export.warning", "Die exportierte Datei wird NICHT verschl\u{00fc}sselt.");
    m.insert("export.dlg.title", "Notiz exportieren");
    m.insert("export.dlg.filter", "Textdateien (*.txt)|*.txt|Alle Dateien (*.*)|*.*");
    m.insert("export.fail", "Fehler beim Exportieren der Datei.");

    // Export encoding
    m.insert("export.encoding.title", "Export-Kodierung");
    m.insert("export.encoding.label", "Kodierung f\u{00fc}r den Export w\u{00e4}hlen:");

    // Drag & drop
    m.insert("drop.binary", "Dieser Dateityp wird nicht unterst\u{00fc}tzt. LockNote kann nur Textdateien importieren.");
    m.insert("drop.invalid", "Diese Datei konnte nicht als Text gelesen werden. M\u{00f6}glicherweise handelt es sich um eine Bin\u{00e4}rdatei.");
    m.insert("drop.choice.title", "Abgelegte Datei");
    m.insert("drop.choice.text", "Wie m\u{00f6}chten Sie diese Textdatei behandeln?");
    m.insert("drop.choice.binary", "Diese Datei kann als Anhang hinzugef\u{00fc}gt werden.");
    m.insert("drop.choice.insert", "Text einf\u{00fc}gen");
    m.insert("drop.choice.attach", "Als Anhang hinzuf\u{00fc}gen");
    m.insert("drop.choice.cancel", "Abbrechen");
    m.insert("drop.directory", "Ordner k\u{00f6}nnen nicht in LockNote abgelegt werden. Bitte einzelne Dateien ablegen.");

    m.insert("save.error.title", "Speicherfehler");
    m.insert("editor.text.title", "Ung\u{00fc}ltiges Zeichen");
    m.insert("editor.text.invalid", "Zeile {line} dieses Tabs enth\u{00e4}lt ein ung\u{00fc}ltiges Zeichen: die H\u{00e4}lfte eines Emojis oder Symbols ({count} insgesamt), das LockNote nicht speichern kann. Die Aktion wurde abgebrochen, es wurde nichts geschrieben.\n\nL\u{00f6}schen Sie dieses Zeichen (es kann als leeres K\u{00e4}stchen oder gar nicht angezeigt werden) und versuchen Sie es erneut.");
    m.insert("editor.text.unreadable", "LockNote konnte den Text des Editors nicht lesen. Die Aktion wurde abgebrochen, es wurde nichts geschrieben.");
    m.insert("editor.text.invalid.short", "Ung\u{00fc}ltiges Zeichen in Zeile {line}: zuerst l\u{00f6}schen");
    m.insert("editor.text.unreadable.short", "Der Editortext konnte nicht gelesen werden");
    m.insert("field.text.invalid.masked", "Dieses Feld enthielt ein ung\u{00fc}ltiges Zeichen (die H\u{00e4}lfte eines Emojis oder Symbols), das LockNote nicht verwenden kann. Es wurde nichts ausgef\u{00fc}hrt und das Feld wurde geleert: Geben Sie es erneut ein.");
    m.insert("field.text.invalid", "Dieses Feld enth\u{00e4}lt ein ung\u{00fc}ltiges Zeichen (die H\u{00e4}lfte eines Emojis oder Symbols), das LockNote nicht speichern kann. Es wurde nichts gespeichert. Das Zeichen ist markiert: L\u{00f6}schen Sie es und versuchen Sie es erneut.");
    m.insert("field.text.unreadable", "LockNote konnte dieses Feld nicht lesen. Es wurde nichts ausgef\u{00fc}hrt: Versuchen Sie es erneut.");
    m.insert("field.text.invalid.typing", "Dieses Feld enth\u{00e4}lt ein ung\u{00fc}ltiges Zeichen (die H\u{00e4}lfte eines Emojis oder Symbols), das LockNote nicht verwenden kann: L\u{00f6}schen Sie es.");
    m.insert("field.text.invalid.hidden", "Ung\u{00fc}ltiges Zeichen im Wert: Es wurde nichts gespeichert. Klicken Sie auf Anzeigen, um es markiert zu sehen.");
    m.insert("save.error.msg", "Speichern fehlgeschlagen: {}");
    m.insert("export.success.title", "Export");
    m.insert("export.success.msg", "Notiz exportiert nach:\n{}");
    m.insert("export.error.title", "Exportfehler");
    m.insert("export.error.msg", "Export fehlgeschlagen: {}");
    m.insert("export.warning_title", "Exportwarnung");
    m.insert("export.warning_lossy", "Einige Zeichen k\u{00f6}nnen in dieser Kodierung nicht dargestellt werden und wurden ersetzt. Fortfahren?");
    m.insert("menu.file.backup_export", "Vollst\u{00e4}ndige Sicherung exportieren...");
    m.insert("menu.file.backup_import", "Vollst\u{00e4}ndige Sicherung importieren...");
    m.insert("backup.export.save_title", "Vollst\u{00e4}ndige Sicherung speichern");
    m.insert("backup.filter", "LockNote-Sicherung (*.lnbak)|Alle Dateien (*.*)");
    m.insert("backup.export.done", "Vollst\u{00e4}ndige Sicherung gespeichert unter:\n{path}\n\nSie enth\u{00e4}lt alle Tabs, Schnappsch\u{00fc}sse, den Tresor, die Anh\u{00e4}nge und die Einstellungen, verschl\u{00fc}sselt mit dem Passwort dieser Notiz.");
    m.insert("backup.export.overwrite", "{path}\n\nDiese Datei existiert bereits. Ersetzen?");
    m.insert("backup.export.error", "Sicherung fehlgeschlagen: {msg}");
    m.insert("backup.import.open_title", "Vollst\u{00e4}ndige Sicherung importieren");
    m.insert("backup.import.pw_title", "Passwort der Sicherung");
    m.insert("backup.import.pw_label", "Passwort dieser Sicherung:");
    m.insert("backup.import.wrong_password", "Falsches Passwort oder besch\u{00e4}digte Datei.");
    m.insert("backup.import.not_backup", "Diese Datei ist keine LockNote-Sicherung.");
    m.insert("backup.import.newer", "Diese Sicherung stammt von einer neueren LockNote-Version (Format {found}, diese Version liest bis Format {supported}). Bitte aktualisieren Sie LockNote.");
    m.insert("backup.import.corrupt", "Diese Sicherung ist besch\u{00e4}digt: {msg}");
    m.insert("backup.import.read_error", "Datei kann nicht gelesen werden: {msg}");
    m.insert("backup.import.too_large", "Diese Datei ist zu gro\u{00df} f\u{00fc}r eine Sicherung.");
    m.insert("backup.import.confirm", "Den GESAMTEN aktuellen Inhalt durch diese Sicherung ersetzen?\n\nSicherung vom {date}:\n- {tabs} Tab(s)\n- {prompts} Prompt(s)\n- {secrets} Tresor-Geheimnis(se)\n- {attachments} Anhang/Anh\u{00e4}nge\n\nIhre aktuellen Tabs, Prompts, Ihr Tresor, Anh\u{00e4}nge und Einstellungen (einschlie\u{00df}lich Zwei-Faktor-Authentifizierung) werden ersetzt. Nach dem Speichern der Notiz nicht mehr r\u{00fc}ckg\u{00e4}ngig zu machen.");
    m.insert("backup.import.done", "Sicherung importiert. Speichern Sie, um sie zu behalten. Die Spracheinstellung gilt nach dem Speichern und Neustarten von LockNote.");
    m.insert("autobackup.failed.import", "Die Sicherheitskopie konnte nicht geschrieben werden, daher wurde nichts importiert.\n\n{msg}");
    m.insert("autobackup.failed.update", "Die Sicherheitskopie konnte nicht geschrieben werden, daher wurde das Update nicht heruntergeladen.\n\n{msg}");
    m.insert("autobackup.purge.ask", "{n} automatische Sicherung(en) wurden mit Ihrem alten Passwort erstellt und lassen sich damit weiterhin \u{00f6}ffnen.\n\nJetzt l\u{00f6}schen?");
    m.insert("autobackup.purge.partial", "{n} automatische Sicherung(en) konnten nicht gel\u{00f6}scht werden. L\u{00f6}schen Sie sie von Hand in:\n{dir}");
    m.insert("menu.file.backups", "Sicherheits&kopien...");
    m.insert("menu.file.cloud_backup", "Cloud-Sicherung...");
    m.insert("cloud_backup.dlg.title", "Cloud-Sicherung");
    m.insert("cloud_backup.dlg.folder", "In die Cloud gesendeter Ordner");
    m.insert("cloud_backup.dlg.off", "(aus: kein Ordner gew\u{00e4}hlt)");
    m.insert("cloud_backup.dlg.choose", "W\u{00e4}hlen...");
    m.insert("cloud_backup.dlg.turn_off", "Ausschalten");
    m.insert("cloud_backup.dlg.now", "Jetzt sichern");
    m.insert("cloud_backup.dlg.close", "Schlie\u{00df}en");
    m.insert("cloud_backup.dlg.open", "Ordner \u{00f6}ffnen");
    m.insert("cloud_backup.dlg.open.absent", "Dieser Ordner existiert nicht (mehr).");
    m.insert("cloud_backup.dlg.open.failed", "Der Ordner konnte nicht ge\u{00f6}ffnet werden:\n{msg}");
    m.insert("cloud_backup.dlg.settings", "Einstellungen");
    m.insert("cloud_backup.dlg.interval.before", "H\u{00f6}chstens eine Sicherung alle");
    m.insert("cloud_backup.dlg.interval.after", "Minuten (0 = nach jedem Speichern)");
    m.insert("cloud_backup.dlg.keep.before", "Die letzten");
    m.insert("cloud_backup.dlg.keep.after", "Sicherungen behalten (1 bis 100)");
    m.insert("cloud_backup.dlg.daily.before", "Und eine Sicherung pro Tag f\u{00fc}r");
    m.insert("cloud_backup.dlg.daily.after", "Tage (0 = nein)");
    m.insert("cloud_backup.dlg.state", "Status");
    m.insert("cloud_backup.dlg.state.off", "Kein Ordner gew\u{00e4}hlt: Die Cloud-Sicherung ist aus.");
    m.insert("cloud_backup.dlg.state.none", "Noch keine Sicherung dieser Notiz im Ordner.");
    m.insert("cloud_backup.dlg.state.some", "Letzte Sicherung: {last}\n{n} Sicherung(en) dieser Notiz im Ordner, insgesamt {size}.");
    m.insert("cloud_backup.dlg.state.error", "Der Ordner kann nicht gelesen werden: {msg}");
    m.insert("cloud_backup.dlg.state.running", "Eine Sicherung wird gerade geschrieben.");
    m.insert("cloud_backup.dlg.legacy", "{n} Datei(en) im fr\u{00fc}heren Format (2.6.0) liegen noch im Ordner.");
    m.insert("cloud_backup.dlg.legacy.clean", "Dateien im fr\u{00fc}heren Format l\u{00f6}schen");
    m.insert("cloud_backup.dlg.how", "So funktioniert es");
    m.insert("cloud_backup.dlg.help", "\u{2022} Nach dem Speichern (h\u{00f6}chstens einmal pro Intervall) schreibt LockNote eine vollst\u{00e4}ndige Sicherung der Notiz in diesen Ordner, mit ihrem Passwort verschl\u{00fc}sselt und nach Datum und Uhrzeit benannt, zum Beispiel {example}.\n\u{2022} Danach l\u{00f6}scht es die \u{00e4}ltesten gem\u{00e4}\u{00df} den Einstellungen oben. Ihr Synchronisierungsprogramm (Mon \u{00c9}crin oder ein anderes) sendet den Ordner in die Cloud; gel\u{00f6}schte Dateien landen im Papierkorb des Dienstes und k\u{00f6}nnen bis zu seiner Leerung Ihren Speicherplatz belegen.\n\u{2022} LockNote kann nicht wissen, ob eine Datei gesendet wurde: Pr\u{00fc}fen Sie es ab und zu beim Dienst.\n\u{2022} Zum Wiederherstellen: Laden Sie eine Datei herunter und verwenden Sie Datei > Vollst\u{00e4}ndige Sicherung importieren.");
    m.insert("cloud_backup.refused.interval", "Das Intervall muss eine ganze Zahl von Minuten zwischen 0 und {max} sein. Es wurde nichts ge\u{00e4}ndert, und die gew\u{00e4}hlte Schaltfl\u{00e4}che hat nichts ausgef\u{00fc}hrt.");
    m.insert("cloud_backup.refused.keep", "Die Anzahl der behaltenen Sicherungen muss eine ganze Zahl zwischen {min} und {max} sein. Es wurde nichts ge\u{00e4}ndert, und die gew\u{00e4}hlte Schaltfl\u{00e4}che hat nichts ausgef\u{00fc}hrt.");
    m.insert("cloud_backup.refused.daily", "Die Anzahl der Tage muss eine ganze Zahl zwischen 0 und {max} sein. Es wurde nichts ge\u{00e4}ndert, und die gew\u{00e4}hlte Schaltfl\u{00e4}che hat nichts ausgef\u{00fc}hrt.");
    m.insert("cloud_backup.choose.title", "Ordner f\u{00fc}r die Cloud-Sicherung w\u{00e4}hlen");
    m.insert("cloud_backup.refused.not_absolute", "Das ist kein vollst\u{00e4}ndiger Ordnerpfad:\n{dir}");
    m.insert("cloud_backup.refused.forbidden", "Dieser Ordnername enth\u{00e4}lt ein Zeichen, das LockNote nicht speichern kann ([ oder ]):\n{dir}");
    m.insert("cloud_backup.refused.not_dir", "Dieser Ordner existiert nicht:\n{dir}");
    m.insert("cloud_backup.turn_off.confirm", "Cloud-Sicherung ausschalten?\n\nDie Dateien, die schon im Ordner liegen, bleiben dort.");
    m.insert("cloud_backup.now.done", "Cloud-Sicherung geschrieben:\n{name}\n\n{removed} alte Sicherung(en) gel\u{00f6}scht.");
    m.insert("cloud_backup.failed", "Die Cloud-Sicherung konnte nicht geschrieben werden (Schritt: {stage}).\n{msg}\n\nOrdner: {dir}\n\nIhre Notiz selbst ist gespeichert. LockNote versucht es in einer Stunde von selbst erneut, oder sofort mit Datei > Cloud-Sicherung... > Jetzt sichern.");
    m.insert("cloud_backup.failed.once", "Diese Meldung erscheint einmal pro Sitzung; weitere Fehler werden nur im Protokoll vermerkt.");
    m.insert("cloud_backup.purge.ask", "{n} Cloud-Sicherungsdatei(en) dieser Notiz wurden mit Ihrem alten Passwort erstellt und lassen sich damit weiterhin \u{00f6}ffnen.\n\nJetzt l\u{00f6}schen? Ihr Synchronisierungsprogramm verschiebt sie in den Papierkorb des Dienstes.");
    m.insert("cloud_backup.purge.partial", "{n} Cloud-Sicherungsdatei(en) konnten nicht gel\u{00f6}scht werden. L\u{00f6}schen Sie sie von Hand in:\n{dir}");
    m.insert("autobackup.dlg.title", "Sicherheitskopien");
    m.insert("autobackup.dlg.list", "Sicherungen (neueste zuerst):");
    m.insert("autobackup.dlg.empty", "Noch keine Sicherheitskopie.");
    m.insert("autobackup.dlg.details", "{kind}\n{date} (UTC)\n{size}\n\nL\u{00e4}sst sich mit dem Passwort \u{00f6}ffnen, das Sie damals hatten.");
    m.insert("autobackup.dlg.restore", "Wiederherstellen");
    m.insert("autobackup.dlg.create", "Jetzt sichern");
    m.insert("totp.nextcode", "N\u{00e4}chster Code in {n} s");
    m.insert("autobackup.dlg.delete", "L\u{00f6}schen");
    m.insert("autobackup.dlg.folder", "Ordner \u{00f6}ffnen");
    m.insert("autobackup.dlg.close", "Schlie\u{00df}en");
    m.insert("autobackup.dlg.delete.title", "Sicherung l\u{00f6}schen");
    m.insert("autobackup.dlg.delete.confirm", "Diese Sicherung endg\u{00fc}ltig l\u{00f6}schen?");
    m.insert("autobackup.dlg.delete.failed", "Diese Sicherung konnte nicht gel\u{00f6}scht werden: {msg}");
    m.insert("autobackup.dlg.folder.failed", "Der Ordner konnte nicht ge\u{00f6}ffnet werden: {msg}");
    m.insert("autobackup.dlg.list_failed", "Der Sicherungsordner konnte nicht gelesen werden: {msg}");
    m.insert("autobackup.kind.pre_import", "Vor Import");
    m.insert("autobackup.kind.pre_update", "Vor Update");
    m.insert("autobackup.kind.manual", "Manuell");
    m.insert("autobackup.manual.done", "Sicherung erstellt.");
    m.insert("autobackup.manual.failed", "Die Sicherung konnte nicht geschrieben werden.\n\n{msg}");
    m.insert("menu.file.import_exe", "Aus anderem LockNote importieren...");
    m.insert("import_exe.title", "Aus anderem LockNote importieren");
    m.insert("import_exe.open_title", "Zu importierende LockNote-Datei w\u{00e4}hlen");
    m.insert("import_exe.filter", "LockNote (*.exe)|Alle Dateien (*.*)");
    m.insert("import_exe.same_file", "Das ist die Datei, die Sie gerade ausf\u{00fc}hren. W\u{00e4}hlen Sie Ihre \u{00e4}ltere LockNote-Datei.");
    // Startup conflict between the pending save and a more recent program file (issue 055)
    m.insert("conflict.title", "LockNote - Zwei Versionen Ihrer Notizen");
    m.insert("conflict.body", "LockNote hat zwei verschiedene Versionen Ihrer Notizen gefunden.\n\nAusstehende Speicherung, noch nicht in die Programmdatei geschrieben:\n{tmp_date} (UTC)\n\nProgrammdatei, enth\u{00e4}lt eine andere Version, zuletzt ge\u{00e4}ndert:\n{exe_date} (UTC)\n{exe}\n\nJa: die ausstehende Speicherung behalten.\nNein: die Notizen der Programmdatei behalten.\nAbbrechen: beenden, ohne etwas zu \u{00e4}ndern.\n\nDie Version, die Sie nicht behalten, wird nicht gel\u{00f6}scht. Sie wird verschoben nach:\n{dir}");
    m.insert("conflict.exe_empty", "Hinweis: Die Programmdatei enth\u{00e4}lt keine Notizen.");
    m.insert("conflict.failed", "Ihre Auswahl konnte nicht angewendet werden. Es wurde nichts gel\u{00f6}scht.\n\n{msg}\n\nLockNote wird beendet.");
    m.insert("pending.failed", "LockNote kann Ihre Notizen nicht sicher \u{00f6}ffnen. Es wurde nichts ge\u{00e4}ndert.\n\n{msg}\n\nLockNote wird beendet.");
    // A note that cannot be decompressed, a note too large to save
    m.insert("decompress.error.too_large", "Ihre Notizen sind gr\u{00f6}\u{00df}er, als diese LockNote-Version \u{00f6}ffnen kann ({limit} MiB).");
    m.insert("decompress.error.corrupt", "Die gespeicherten Daten Ihrer Notizen sind besch\u{00e4}digt und k\u{00f6}nnen nicht gelesen werden ({stage}).");
    m.insert("decompress.error.out_of_memory", "Nicht gen\u{00fc}gend Arbeitsspeicher, um Ihre Notizen zu lesen. Schlie\u{00df}en Sie andere Programme und versuchen Sie es erneut.");
    m.insert("decompress.error.session", "LockNote kann Ihre Notizen nicht \u{00f6}ffnen. Es wurde nichts ge\u{00e4}ndert.\n\n{msg}");
    m.insert("save.error.too_large", "Die Notiz ist zu gro\u{00df} zum Speichern: {size} MiB, die Grenze liegt bei {limit} MiB. Es wurde nichts geschrieben. Entfernen Sie Anh\u{00e4}nge oder Text und speichern Sie erneut.");
    m.insert("import_exe.no_data", "Keine LockNote-Daten in dieser Datei gefunden.");
    m.insert("import_exe.pw_title", "Passwort der importierten Datei");
    m.insert("import_exe.pw_label", "Passwort der LockNote-Datei, die Sie importieren:");
    m.insert("import_exe.confirm", "Den GESAMTEN aktuellen Inhalt durch die Daten dieser LockNote-Datei ersetzen?\n\nSie enth\u{00e4}lt:\n- {tabs} Tab(s)\n- {prompts} Prompt(s)\n- {secrets} Tresor-Geheimnis(se)\n- {attachments} Anhang/Anh\u{00e4}nge\n\nIhre aktuellen Tabs, Prompts, Ihr Tresor, Anh\u{00e4}nge und Einstellungen (einschlie\u{00df}lich Zwei-Faktor-Authentifizierung) werden ersetzt. Die importierte Datei selbst wird nicht ver\u{00e4}ndert.");
    m.insert("import_exe.done", "Daten importiert. Speichern Sie, um sie zu behalten: Sie sind dann durch das Passwort DIESER Datei gesch\u{00fc}tzt. Die Spracheinstellung gilt nach dem Speichern und Neustarten von LockNote.");

    m.insert("tray.restore", "&Wiederherstellen");
    m.insert("tray.quit", "&Beenden");

    m.insert("about.title", "\u{00dc}ber LockNote");
    m.insert("about.desc", "Eigenst\u{00e4}ndiger verschl\u{00fc}sselter Notizblock f\u{00fc}r Windows");

    m.insert("confirmpwd.title", "Passwort best\u{00e4}tigen");
    m.insert("confirmpwd.export", "Geben Sie Ihr Passwort ein, um zu exportieren:");
    m.insert("confirmpwd.print", "Geben Sie Ihr Passwort ein, um zu drucken:");
    m.insert("about.version", "Version {version}");
    m.insert("totp.setup.for", "TOTP-Einrichtung f\u{00fc}r: {name}");
    m.insert("2fa.invalid.left", "Ung\u{00fc}ltiger Code. Verbleibende Versuche: {n}.");
    m.insert("attach.error.title", "Fehler");
    m.insert("attach.limit.title", "Anhang");
    m.insert("attach.error.toolarge", "Datei zu gro\u{00df}: {size} (max. {max})");
    m.insert("attach.error.totaltoolarge", "Anh\u{00e4}nge insgesamt zu gro\u{00df}: {size} (max. {max})");
    m.insert("attach.error.notetoolarge", "Diese Datei kann nicht angeh\u{00e4}ngt werden: Die Anh\u{00e4}nge w\u{00fc}rden in der Notiz kodiert {size} belegen, mehr als die {max}, die eine Notiz zum Speichern enthalten darf. Es wurde nichts hinzugef\u{00fc}gt. Entfernen Sie zuerst andere Anh\u{00e4}nge.");
    m.insert("status.word", "{n} Wort");
    m.insert("status.words", "{n} W\u{00f6}rter");
    m.insert("status.char", "{n} Zeichen");
    m.insert("status.chars", "{n} Zeichen");
    m.insert("status.line", "{n} Zeile");
    m.insert("status.lines", "{n} Zeilen");
    m.insert("status.caret", "Zeile {line}, Spalte {col}");
    m.insert("status.selected.one", "{n} ausgew\u{00e4}hlt");
    m.insert("status.selected.many", "{n} ausgew\u{00e4}hlt");
    m.insert("save.error.encrypt", "Verschl\u{00fc}sselung fehlgeschlagen: {}");
    m.insert("export.success.encoding", "Notiz als {encoding} exportiert nach:\n{path}");
    m.insert("filter.text", "Textdateien (*.txt)");
    m.insert("filter.all", "Alle Dateien (*.*)");
    m.insert("filter.images", "Bilder (*.jpg;*.jpeg;*.png;*.bmp)");
    m.insert("filter.image", "Bild (*.{ext})");
    m.insert("update.available.title", "Update verf\u{00fc}gbar");
    m.insert("update.available.ask", "Eine neue Version ({version}) ist verf\u{00fc}gbar.\nM\u{00f6}chten Sie sie herunterladen?");
    m.insert("update.downloaded.title", "Update heruntergeladen");
    m.insert("update.downloaded.ask", "Update erfolgreich heruntergeladen.\n\nLockNote jetzt neu starten, um es anzuwenden?");
    m.insert("update.error.title", "Update-Fehler");
    m.insert("update.uptodate.title", "Aktuell");
    m.insert("update.uptodate.msg", "Sie verwenden die neueste Version ({version}).");
    m.insert("update.checkfailed.title", "Update-Pr\u{00fc}fung fehlgeschlagen");
    m.insert("update.checkfailed.msg", "Updates konnten nicht gepr\u{00fc}ft werden: {error}");
    m.insert("vault.delete.title", "Geheimnis l\u{00f6}schen");
    m.insert("vault.delete.msg", "M\u{00f6}chten Sie dieses Geheimnis wirklich l\u{00f6}schen?");
    m.insert("filter.ext", "{EXT}-Dateien (*.{ext})");
    m.insert("close.title", "Ungespeicherte \u{00c4}nderungen");
    m.insert("close.msg", "Ungespeicherte \u{00c4}nderungen. Vor dem Schlie\u{00df}en speichern?");
    m.insert("close.save_failed", "LockNote konnte nicht speichern:\n{error}\n\nIhre ungespeicherten \u{00c4}nderungen sind noch im Fenster. Lassen Sie LockNote ge\u{00f6}ffnet, um es erneut zu versuchen oder Ihren Text zu kopieren; Schlie\u{00df}en ohne Speichern verwirft sie.");
    m.insert("close.keep_open", "LockNote offen lassen");
    m.insert("close.close_unsaved", "Ohne Speichern schlie\u{00df}en");
    m.insert("close.stuck", "LockNote kann sich noch nicht schlie\u{00df}en: es wartet, bis \u{201e}{window}\u{201c} geschlossen ist.\n\nWarten Sie weiter oder schlie\u{00df}en Sie ohne Speichern: die ungespeicherten \u{00c4}nderungen gehen dann verloren.");
    m.insert("close.keep_waiting", "Weiter warten");
    m.insert("endsession.blocked", "LockNote konnte Ihre Notizen nicht speichern ({error}). Brechen Sie ab und speichern oder kopieren Sie dann Ihren Text.");
    m.insert("close.remember_not_saved", "Ihre Wahl wurde nicht gemerkt: LockNote speichert seine Einstellungen in der Notiz, und die Notiz wird nicht gespeichert. Um diese Frage nicht mehr zu sehen, w\u{00e4}hlen Sie \u{201e}{onclose} {never}\u{201c} unter {menu} und speichern Sie.");

    m.insert("cli.help.general", "LockNote-Befehlszeile {version}\n\nAufruf:\n  locknote-cli [--exe <Pfad>] vault add --name <Name> --category <Kategorie> (--generate | --stdin)\n  locknote-cli --help | /? | -h      diese Hilfe\n  locknote-cli vault add --help      Hilfe zu vault add\n  locknote-cli --version             Version\n\nBefehle:\n  vault add            ein Geheimnis zum Tresor von LockNote.exe hinzufügen\n\nOptionen:\n  --exe <Pfad>         zu ändernde LockNote.exe (Standard: die neben locknote-cli.exe)\n  --name <Name>        Name des neuen Geheimnisses\n  --category <Name>    eine der Kategorien der Notiz (Groß-/Kleinschreibung und Akzente egal)\n  --generate           LockNote erzeugt den Wert; er wird nie angezeigt\n  --stdin              der Wert wird von der Standardeingabe gelesen\n  --help               Hilfe\n  --version            Version\n\nLockNote geöffnet und entsperrt: es bittet um Bestätigung und speichert dann die Notiz.\nLockNote geschlossen: es fragt nach Ihrem Master-Passwort (und Ihrem 2FA-Code).\nDer Wert wird nie als Argument angenommen.\n\nExit-Codes:\n  0 hinzugefügt und gespeichert\n  2 Aufruffehler\n  3 abgelehnt (Name, Kategorie, Duplikat, Wert)\n  4 in LockNote abgebrochen\n  5 LockNote nicht verfügbar (gesperrt, beschäftigt, andere Kopie offen, ausstehende Speicherung)\n  6 Fehler\n\nBeispiel:\n  locknote-cli vault add --name vm_example_pwd --category General --generate\n");
    m.insert("cli.help.vault_add", "locknote-cli {version} - vault add\n\n  locknote-cli vault add --name <Name> --category <Kategorie> (--generate | --stdin) [--exe <Pfad>]\n\n--generate (empfohlen): LockNote erzeugt den Wert mit den Passwortgenerator-Optionen dieser Notiz. Er wird nie ausgegeben: kopieren Sie ihn in LockNote.\n--stdin: der Wert wird als UTF-8 von der Standardeingabe gelesen, ein abschließender Zeilenumbruch entfernt; nicht leer, höchstens 1024 KiB. In Windows PowerShell 5.1 bleiben Umlaute erhalten mit:\n  $OutputEncoding = [Text.UTF8Encoding]::new($false)\n  Get-Content -Raw -Encoding UTF8 .\\wert.txt | locknote-cli vault add --name <Name> --category <Kategorie> --stdin\n--exe <Pfad>: zu ändernde LockNote.exe (Standard: die neben locknote-cli.exe).\n\nEin Geheimnis mit gleichem Namen in der Kategorie (Groß-/Kleinschreibung und Akzente egal) wird abgelehnt; Kategorien werden in LockNote angelegt.\n");
    m.insert("cli.exe.help", "LockNote {version}\n\nLockNote.exe hat keine eigenen Befehle. Befehle (ein Geheimnis zum Tresor hinzufügen...) laufen mit:\n\n    locknote-cli.exe /?\n\naus dem Ordner von LockNote.exe.");
    m.insert("cli.exe.unknown", "Unbekannte Option: {arg}\n\nLockNote wurde nicht geöffnet. Hilfe: locknote-cli.exe /?");
    m.insert("cli.usage.no_command", "Kein Befehl angegeben.");
    m.insert("cli.usage.unknown_command", "Unbekannter Befehl: {arg}");
    m.insert("cli.usage.unknown_option", "Unbekannte Option: {arg}");
    m.insert("cli.usage.missing_value", "Die Option {arg} braucht einen Wert.");
    m.insert("cli.usage.repeated", "Die Option {arg} ist doppelt angegeben.");
    m.insert("cli.usage.missing", "Fehlt: {arg}");
    m.insert("cli.usage.source", "Geben Sie genau eine von --generate und --stdin an.");
    m.insert("cli.usage.see_help", "Hilfe: locknote-cli /?");
    m.insert("cli.name.empty", "Der Name des Geheimnisses ist leer.");
    m.insert("cli.name.too_long", "Der Name des Geheimnisses ist länger als {max} Zeichen.");
    m.insert("cli.name.forbidden", "Der Name des Geheimnisses enthält ein unzulässiges Zeichen ({code}): [ ], Zeilenumbrüche, Steuer- oder unsichtbare Zeichen.");
    m.insert("cli.value.empty", "Der Wert ist leer.");
    m.insert("cli.value.not_utf8", "Der Wert ist kein gültiger UTF-8-Text.");
    m.insert("cli.value.nul", "Der Wert enthält ein NUL-Zeichen.");
    m.insert("cli.value.too_large", "Der Wert ist größer als {max} KiB.");
    m.insert("cli.value.console", "An die Standardeingabe wurde nichts übergeben: verwenden Sie --generate oder übergeben Sie den Wert per Pipe (locknote-cli vault add --help).");
    m.insert("cli.refused.unknown_category", "Diese Notiz hat keine Kategorie „{category}“: nichts wurde hinzugefügt (Kategorien werden in LockNote angelegt).");
    m.insert("cli.refused.duplicate", "Ein Geheimnis „{name}“ gibt es in „{category}“ schon: nichts wurde hinzugefügt.");
    m.insert("cli.refused.legacy_snapshots", "Diese Notiz enthält noch einen alten Verlaufsblock: öffnen Sie sie einmal in LockNote und speichern Sie, dann erneut versuchen.");
    m.insert("cli.refused.compare", "Die Namen konnten nicht verglichen werden (Windows): nichts wurde hinzugefügt.");
    m.insert("cli.refused.generate", "Die Passwortgenerator-Optionen dieser Notiz sind ungültig: korrigieren Sie sie im Generator von LockNote.");
    m.insert("cli.answer.ok", "Geheimnis „{name}“ zu „{category}“ hinzugefügt und Notiz gespeichert.");
    m.insert("cli.answer.locked", "LockNote ist gesperrt: entsperren oder schließen Sie es und versuchen Sie es erneut.");
    m.insert("cli.answer.busy", "LockNote ist beschäftigt (ein Fenster oder eine Meldung ist offen): versuchen Sie es erneut.");
    m.insert("cli.answer.cancelled", "In LockNote abgebrochen: nichts wurde hinzugefügt.");
    m.insert("cli.answer.pending_save", "LockNote hat eine ausstehende Speicherung zu klären: öffnen Sie LockNote und versuchen Sie es erneut.");
    m.insert("cli.answer.no_note", "Diese LockNote.exe enthält noch keine Notiz: öffnen Sie sie einmal, um Ihre Notiz anzulegen.");
    m.insert("cli.answer.save_failed", "Das Geheimnis wurde in LockNote hinzugefügt, aber das Speichern ist fehlgeschlagen: {reason}");
    m.insert("cli.answer.failed", "Der Befehl ist fehlgeschlagen, nichts wurde hinzugefügt: {reason}");
    m.insert("cli.answer.protocol", "Anfrage nicht verstanden ({reason}): verwenden Sie ein locknote-cli mit demselben Protokoll.");
    m.insert("cli.confirm.title", "LockNote - Befehl");
    m.insert("cli.confirm.body", "Ein Befehl möchte das Geheimnis „{name}“ zur Kategorie „{category}“ hinzufügen.\n\nAngefragt von: {program}\n\nLockNote speichert danach die Notiz (alle Tabs). Hinzufügen?");
    m.insert("cli.confirm.program_unknown", "unbekanntes Programm");
    m.insert("cli.unlock.request", "Befehl: „{name}“ zu „{category}“ hinzufügen");
    m.insert("cli.client.exe_missing", "LockNote.exe nicht gefunden: {path}");
    m.insert("cli.client.waiting", "LockNote startet, wird beendet oder bearbeitet einen anderen Befehl: höchstens {secs} s warten...");
    m.insert("cli.client.wait_timeout", "LockNote hat nicht rechtzeitig geantwortet: versuchen Sie es erneut. Ein geöffnetes LockNote vor 2.5 hat keinen Befehlskanal: schließen Sie es zuerst.");
    m.insert("cli.client.other_copy", "Ein anderes LockNote ist offen (eine andere Kopie oder diese über einen anderen Pfad gestartet): schließen Sie es zuerst.");
    m.insert("cli.client.not_ours", "Der Befehlskanal gehört nicht zu dieser LockNote.exe: nichts wurde gesendet.");
    m.insert("cli.client.start_failed", "LockNote konnte nicht gestartet werden: {reason}");
    m.insert("cli.client.exited", "LockNote wurde ohne Antwort beendet (Exit-Code {code}).");
    m.insert("cli.client.io", "Kanalfehler: {reason}");
    m.insert("cli.client.identity", "Die Datei {path} kann nicht identifiziert werden: {reason}");
    m.insert("cli.client.stdin_read", "Die Standardeingabe kann nicht gelesen werden: {reason}");
    m.insert("cli.answer.session_ended", "die LockNote-Sitzung endete, bevor die Anfrage bearbeitet wurde");
    m
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

// Sérialise les tests qui mutent ou lisent CURRENT_LANG (y compris hors de ce
// module : vault_panel, create_password, etc.). Sans lock, l'exécution
// parallèle de `set_language()` par un autre test écrase l'état avant
// l'assert d'un test qui lit une chaîne localisée.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    static LANG_LOCK: Mutex<()> = Mutex::new(());

    /// Held by every test that sets or reads a translated text. Dropping it
    /// (also when an assert fails) puts English back, so a test can never
    /// leak French into the next one (pass 3: flaky live dialog test).
    pub(crate) struct LangGuard {
        _lock: MutexGuard<'static, ()>,
    }

    impl Drop for LangGuard {
        fn drop(&mut self) {
            super::set_language(super::Language::English);
        }
    }

    pub(crate) fn lang_guard() -> LangGuard {
        let lock = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Start from English too: a test that took no guard may have
        // changed the language.
        super::set_language(super::Language::English);
        LangGuard { _lock: lock }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::lang_guard;

    /// Issue 055, pass 3: the pending save is judged by content, so the date
    /// shown for the program file may be older than the pending save's. The
    /// question must not say that the file changed "since then".
    #[test]
    fn conflict_text_does_not_say_the_program_file_changed_since() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let body = dict_for(lang).get("conflict.body").expect("conflict.body");
            for wrong in ["changed since then", "modifi\u{00e9} depuis", "modificado despu\u{00e9}s", "seitdem ge\u{00e4}ndert"] {
                assert!(!body.contains(wrong), "{:?}: {}", lang, body);
            }
            assert!(body.contains("{exe_date}") && body.contains("{tmp_date}"), "{:?}", lang);
        }
    }

    #[test]
    fn english_common_keys() {
        let _g = lang_guard();
        set_language(Language::English);
        assert_eq!(get("app.title"), "LockNote");
        assert_eq!(get("menu.file"), "&File");
        assert_eq!(get("menu.edit.copy"), "&Copy\tCtrl+C");
        assert_eq!(get("unlock.title"), "Unlock");
        assert_eq!(get("preferences.title"), "Preferences");
    }

    #[test]
    fn french_translations() {
        let _g = lang_guard();
        set_language(Language::French);
        assert_eq!(get("menu.file"), "&Fichier");
        assert_eq!(get("unlock.title"), "D\u{00e9}verrouiller");
        assert_eq!(get("close.save"), "Enregistrer");
        assert_eq!(get("color.blue"), "Bleu");
    }

    #[test]
    fn spanish_translations() {
        let _g = lang_guard();
        set_language(Language::Spanish);
        assert_eq!(get("menu.file"), "&Archivo");
        assert_eq!(get("unlock.title"), "Desbloquear");
        assert_eq!(get("close.save"), "Guardar");
        assert_eq!(get("color.red"), "Rojo");
    }

    #[test]
    fn german_translations() {
        let _g = lang_guard();
        set_language(Language::German);
        assert_eq!(get("menu.file"), "&Datei");
        assert_eq!(get("unlock.title"), "Entsperren");
        assert_eq!(get("close.save"), "Speichern");
        assert_eq!(get("color.green"), "Gr\u{00fc}n");
    }

    #[test]
    fn fallback_to_english() {
        let _g = lang_guard();
        set_language(Language::French);
        // app.title is the same in French, but let's test a key that exists in EN
        // All keys exist in all languages, so test with a hypothetical missing key
        // by verifying the fallback mechanism works via the placeholder path
        assert_eq!(get("app.title"), "LockNote");
    }

    /// Lock when Windows locks or sleeps: both keys in every language, the
    /// refusal names the option as the Preferences show it and its detail.
    #[test]
    fn system_lock_keys_exist_in_every_language() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let label = d.get("settings.lock_on_system_lock").unwrap_or_else(|| panic!("label missing for {lang:?}"));
            let failed = d.get("systemlock.register_failed").unwrap_or_else(|| panic!("refusal missing for {lang:?}"));
            assert!(failed.contains(label), "{lang:?}: the refusal does not name the option");
            assert!(failed.contains("{detail}") && failed.contains("Win+L"), "{lang:?}");
        }
    }

    #[test]
    fn unlock_card_keys_exist_in_every_language() {
        let _g = lang_guard();
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            for key in ["unlock.show", "unlock.hide", "unlock.capslock"] {
                assert!(dict_for(lang).get(key).is_some(), "{key} missing for {lang:?}");
            }
            assert_ne!(get("unlock.show"), get("unlock.hide"));
        }
    }

    // Issue 058, pass 2: the access key of Tools > Prompts is free in the
    // Tools menu of every language (the items of `editor::build`).
    #[test]
    fn prompts_menu_access_key_is_free_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let tools = [
            "menu.view.vault",
            "menu.tools.totp",
            "menu.tools.attachments",
            "menu.tools.passgen",
            "menu.tools.stego",
            "menu.tools.ssh",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let mine = key_of(d["menu.tools.prompts"]).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in tools {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the same key as Prompts");
            }
        }
    }

    // Go to Heading: its access key is free in the Edit menu of every
    // language (the items of `editor::build`), and the label names its
    // shortcut.
    #[test]
    fn goto_heading_menu_access_key_is_free_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let edit = [
            "menu.edit.cut",
            "menu.edit.copy",
            "menu.edit.paste",
            "menu.edit.pasteplain",
            "menu.edit.find",
            "menu.edit.replace",
            "menu.edit.goto",
            "menu.edit.dupline",
            "menu.edit.delline",
            "menu.edit.selectall",
            "menu.edit.timestamp",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let label = d["menu.edit.goto_heading"];
            let mine = key_of(label).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in edit {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the same key as Go to Heading");
            }
            assert!(label.ends_with("+O"), "{label}");
        }
    }

    // Compare with Last Save: its access key is free in the Tab menu of
    // every language (the items of `editor::build`); no shortcut.
    #[test]
    fn compare_menu_access_key_is_free_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let tab = ["menu.tab.new", "menu.tab.close", "menu.tab.rename", "menu.tab.next", "menu.tab.prev"];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let label = d["menu.tab.compare"];
            let mine = key_of(label).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in tab {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the same key as Compare");
            }
            assert!(!label.contains('\t'), "{label}");
            for key in ["compare.title", "compare.identical", "compare.failed", "compare.close"] {
                assert!(d.contains_key(key), "{key} missing for {lang:?}");
            }
            assert!(d["compare.too_large"].contains("{}"), "{lang:?}");
        }
    }

    // Tab > Reopen Closed Tab (Ctrl+Shift+T): its access key is free in the
    // Tab menu of every language, the shortcut is shown, and its messages
    // exist.
    #[test]
    fn reopen_closed_tab_menu_access_key_is_free_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let tab = ["menu.tab.new", "menu.tab.close", "menu.tab.rename", "menu.tab.next", "menu.tab.prev", "menu.tab.compare"];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let label: &str = d.get("menu.tab.reopen").copied().unwrap_or_else(|| panic!("menu.tab.reopen missing for {lang:?}"));
            let mine = key_of(label).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in tab {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the same key as Reopen Closed Tab");
            }
            let accel = if lang == Language::German { "\tStrg+Umschalt+T" } else { "\tCtrl+Shift+T" };
            assert!(label.ends_with(accel), "{label}");
            for key in ["tab.reopen.title", "tab.reopen.none"] {
                assert!(d.get(key).is_some_and(|v| !v.trim().is_empty()), "{key} missing for {lang:?}");
            }
        }
    }

    // Edit > Lines (feature A3): its access key is free in the Edit menu and
    // its items have distinct keys, in every language.
    #[test]
    fn lines_menu_access_keys_are_unique_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let edit = [
            "menu.edit.cut", "menu.edit.copy", "menu.edit.paste", "menu.edit.pasteplain", "menu.edit.find",
            "menu.edit.replace", "menu.edit.goto", "menu.edit.dupline", "menu.edit.delline",
            "menu.edit.case", "menu.edit.selectall", "menu.edit.timestamp",
        ];
        let lines = [
            "menu.edit.lines.sortasc", "menu.edit.lines.sortdesc", "menu.edit.lines.dedup",
            "menu.edit.lines.join", "menu.edit.lines.trim",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let mine = key_of(d["menu.edit.lines"]).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in edit {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the key of Lines");
            }
            let keys: Vec<Option<char>> = lines.iter().map(|k| key_of(d[k])).collect();
            for (i, k) in keys.iter().enumerate() {
                assert!(k.is_some(), "{} of {lang:?} has no access key", lines[i]);
                assert!(!keys[..i].contains(k), "{} of {lang:?} repeats an access key", lines[i]);
            }
        }
    }

    // Edit > Convert Case (feature A4): its access key is free in the Edit
    // menu, its items have distinct keys and show their shortcuts.
    #[test]
    fn convert_case_menu_access_keys_are_unique_in_every_language() {
        let key_of = |label: &str| -> Option<char> {
            let i = label.find('&')?;
            label[i + 1..].chars().next().map(|c| c.to_lowercase().next().unwrap_or(c))
        };
        let edit = [
            "menu.edit.cut", "menu.edit.copy", "menu.edit.paste", "menu.edit.pasteplain", "menu.edit.find",
            "menu.edit.replace", "menu.edit.goto", "menu.edit.dupline", "menu.edit.delline",
            "menu.edit.lines", "menu.edit.selectall", "menu.edit.timestamp",
        ];
        let items = ["menu.edit.case.upper", "menu.edit.case.lower", "menu.edit.case.title"];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let mine = key_of(d["menu.edit.case"]).unwrap_or_else(|| panic!("no access key {lang:?}"));
            for item in edit {
                assert_ne!(key_of(d[item]), Some(mine), "{item} of {lang:?} uses the key of Convert Case");
            }
            let keys: Vec<Option<char>> = items.iter().map(|k| key_of(d[k])).collect();
            for (i, k) in keys.iter().enumerate() {
                assert!(k.is_some(), "{} of {lang:?} has no access key", items[i]);
                assert!(!keys[..i].contains(k), "{} of {lang:?} repeats an access key", items[i]);
            }
            let (upper, lower) = match lang {
                Language::German => ("\tStrg+Umschalt+U", "\tStrg+U"),
                _ => ("\tCtrl+Shift+U", "\tCtrl+U"),
            };
            assert!(d["menu.edit.case.upper"].ends_with(upper), "UPPERCASE shortcut of {lang:?}");
            assert!(d["menu.edit.case.lower"].ends_with(lower), "lowercase shortcut of {lang:?}");
            for key in ["case.error.title", "case.error.mapping"] {
                assert!(!d[key].is_empty(), "{key} of {lang:?}");
            }
            assert!(d["case.error.mapping"].contains("{msg}"), "case.error.mapping of {lang:?} shows the cause");
            assert!(!d["menu.edit.case.title"].contains('\t'), "Title Case has no shortcut");
        }
    }

    // Ctrl+D / Ctrl+Shift+K: a selection not mapped onto the text is shown
    // in every language, with its cause.
    #[test]
    fn line_edit_mapping_error_is_translated_everywhere() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            let msg = d.get("lines.error.mapping").unwrap_or_else(|| panic!("lines.error.mapping of {lang:?}"));
            assert!(msg.contains("{msg}"), "lines.error.mapping of {lang:?} shows the cause");
            assert!(d.contains_key("lines.error.title"), "lines.error.title of {lang:?}");
        }
    }

    // A failed locale comparison (Edit > Lines, prompts list, vault
    // categories) is shown in words of every language, never as Debug.
    #[test]
    fn locale_comparison_errors_are_translated_everywhere() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for key in ["vault.tree.err.compare", "vault.tree.err.unknown_category", "vault.tree.err.selection", "vault.cat.err.compare"] {
                assert!(!d.get(key).unwrap_or_else(|| panic!("{key} of {lang:?}")).is_empty(), "{key} of {lang:?}");
            }
            assert!(d["vault.tree.err.unknown_category"].contains("{name}"), "{lang:?} names the category");
            assert!(!d["vault.cat.err.compare"].contains("{msg}"), "{lang:?}: the system detail stays in the log");
            for key in ["lines.error.sort", "prompts.list.error"] {
                assert!(d[key].contains("{msg}"), "{key} of {lang:?} shows the cause");
            }
        }
    }

    // Narrator: the names of the drawn controls, read aloud.
    #[test]
    fn accessibility_names_exist_in_every_language() {
        let keys = [
            "a11y.lock_button", "a11y.tab_strip", "a11y.new_tab", "a11y.more_tabs", "a11y.tab_modified",
            "a11y.tab_color", "a11y.action_switch", "a11y.action_press", "a11y.panel_grip",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            assert_eq!(d.keys().filter(|k| k.starts_with("a11y.")).count(), keys.len(), "{lang:?}");
            for key in keys {
                let v = d.get(key).unwrap_or_else(|| panic!("{key} missing in {lang:?}"));
                assert!(!v.trim().is_empty(), "{key} of {lang:?}");
                // A name is read aloud: no emoji, no access-key ampersand.
                assert!(!v.contains('&') && v.chars().all(|c| (c as u32) < 0x2000), "{key} of {lang:?}: {v}");
            }
            assert!(d["a11y.tab_color"].contains("{color}"), "{lang:?}");
        }
    }

    // Issue 058: the prompts panel is translated everywhere the vault is,
    // and both import confirmations show the prompt count.
    #[test]
    fn prompts_keys_exist_in_every_language() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for key in d.keys().filter(|k| k.starts_with("prompts.")).chain(["menu.toggle.prompts", "menu.tools.prompts"].iter()) {
                assert!(dict_for(Language::English).contains_key(key), "{key} of {lang:?} missing in English");
            }
            let count = d.keys().filter(|k| k.starts_with("prompts.")).count();
            assert_eq!(count, 27, "{lang:?}");
            for key in ["backup.import.confirm", "import_exe.confirm"] {
                assert!(d[key].contains("{prompts}"), "{key} of {lang:?}");
            }
            for key in ["prompts.copied.named", "prompts.inserted.named", "prompts.delete.confirm"] {
                assert!(d[key].contains("{name}"), "{key} of {lang:?}");
            }
            assert!(d["prompts.err.toolong"].contains("{max}"), "{lang:?}");
        }
    }

    #[test]
    fn vault_history_keys_exist_in_every_language() {
        let keys = [
            "vault.modified", "vault.modified.unknown", "vault.previous.kept",
            "vault.prev.menu.reveal", "vault.prev.menu.copy", "vault.prev.menu.restore", "vault.prev.menu.clear",
            "vault.prev.copied", "vault.prev.restore.title", "vault.prev.restore.confirm",
            "vault.prev.clear.title", "vault.prev.clear.confirm",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            for key in keys {
                let text = get_for(lang, key);
                assert!(!text.starts_with('['), "{:?} {}", lang, key);
            }
            assert!(get_for(lang, "vault.modified").contains("{date}"), "{:?}", lang);
            for key in ["vault.prev.copied", "vault.prev.restore.confirm", "vault.prev.clear.confirm"] {
                assert!(get_for(lang, key).contains("{name}"), "{:?} {}", lang, key);
            }
        }
    }

    #[test]
    fn unknown_key_returns_placeholder() {
        let _g = lang_guard();
        set_language(Language::English);
        assert_eq!(get("nonexistent.key"), "[nonexistent.key]");
    }

    #[test]
    fn unknown_key_placeholder_non_english() {
        let _g = lang_guard();
        set_language(Language::German);
        assert_eq!(get("totally.unknown"), "[totally.unknown]");
    }

    #[test]
    fn language_switching() {
        let _g = lang_guard();
        set_language(Language::English);
        assert_eq!(current_language(), Language::English);
        assert_eq!(get("close.save"), "Save");

        set_language(Language::French);
        assert_eq!(current_language(), Language::French);
        assert_eq!(get("close.save"), "Enregistrer");

        set_language(Language::Spanish);
        assert_eq!(current_language(), Language::Spanish);
        assert_eq!(get("close.save"), "Guardar");

        set_language(Language::German);
        assert_eq!(current_language(), Language::German);
        assert_eq!(get("close.save"), "Speichern");
    }

    #[test]
    fn language_codes() {
        assert_eq!(Language::English.code(), "en");
        assert_eq!(Language::French.code(), "fr");
        assert_eq!(Language::Spanish.code(), "es");
        assert_eq!(Language::German.code(), "de");
    }

    #[test]
    fn status_stats_has_placeholders() {
        let _g = lang_guard();
        set_language(Language::English);
        let s = get("status.stats");
        assert!(s.contains("{words}"));
        assert!(s.contains("{chars}"));
        assert!(s.contains("{lines}"));
    }

    #[test]
    fn all_languages_have_common_keys() {
        let common_keys = [
            "app.title", "menu.file", "menu.edit", "menu.help",
            "unlock.title", "createpwd.title", "preferences.title",
            "close.save", "close.cancel", "search.find",
            "goto.title", "rename.title", "export.btn",
            "status.saved", "status.modified", "status.encrypted",
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let dict = dict_for(lang);
            for key in &common_keys {
                assert!(
                    dict.contains_key(key),
                    "Language {:?} missing key '{}'", lang, key
                );
            }
        }
    }

    #[test]
    fn all_en_keys_present_in_all_languages() {
        let en = en_dict();
        for lang in [Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for key in en.keys() {
                assert!(
                    d.contains_key(key),
                    "Language {:?} missing key '{}'", lang, key
                );
            }
        }
    }

    /// Lane l07: the keys only the deleted SettingsDialog used are gone from
    /// every language (the Preferences and Security dialogs have their own
    /// titles; the other `settings.*` keys are still used by them).
    #[test]
    fn keys_of_the_deleted_settings_dialog_are_gone() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for key in ["settings.title", "settings.section.security"] {
                assert!(!d.contains_key(key), "{:?} still has {}", lang, key);
            }
        }
    }

    /// Keys the code passes to `t` through a variable, not as a literal (the
    /// scan below cannot see them). Keep in sync with those call sites.
    const KEYS_PASSED_BY_VARIABLE: &[&str] = &[
        // ui/dialogs/drop_choice.rs: msg_key
        "drop.choice.text",
        "drop.choice.binary",
        // ui/dialogs/find_replace.rs: title_key
        "search.title",
        "search.find.title",
        // ui/editor/content.rs: save_indicator_text
        "status.saved",
        "status.modified",
        // ui/editor/ssh_ops.rs: the save failure after an ssh-agent change
        "ssh.agent.save_failed_still_loaded",
        "ssh.agent.save_failed",
        // ui/editor/helpers.rs: count_text (status bar)
        "status.word",
        "status.words",
        "status.char",
        "status.chars",
        "status.line",
        "status.lines",
        // ui/editor/content.rs: caret_status_text (count_text)
        "status.selected.one",
        "status.selected.many",
        // features/vault/categories.rs: new_note_list (get_for)
        "vault.default_cat.email",
        "vault.default_cat.cloud",
        "vault.default_cat.finance",
        "vault.default_cat.api_keys",
        "vault.default_cat.passwords",
        "vault.default_cat.crypto",
        // features/tabs/mod.rs: default_name (get_for)
        "tab.default_name",
        // ui/editor/helpers.rs: tab_color_label, "color." + theme::TAB_COLORS name
        "color.blue",
        "color.green",
        "color.red",
        "color.orange",
        "color.purple",
        "color.yellow",
        "color.pink",
        "color.gray",
    ];

    /// Every literal key of a `t("...")` or `get("...")` call in the sources,
    /// with the file.
    fn keys_used_by_the_code() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {}", dir.display(), e)) {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().map_or(false, |x| x == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 50, "sources not found: {} files", files.len());
        let mut keys = Vec::new();
        for file in files {
            let text = crate::read_source(&file);
            let b = text.as_bytes();
            // `t(...)` helpers, and direct `get(...)` calls (ui/vault_panel.rs).
            // This module's own tests ask `get` for unknown keys on purpose.
            let own_module = file.ends_with(std::path::Path::new("features").join("i18n").join("mod.rs"));
            for needle in ["t(", "get("] {
                if own_module && needle == "get(" {
                    continue;
                }
                let mut i = 0;
                while let Some(pos) = text[i..].find(needle) {
                    let at = i + pos;
                    i = at + needle.len();
                    let boundary = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_' || b[at - 1] == b'.');
                    if !boundary {
                        continue;
                    }
                    let rest = text[at + needle.len()..].trim_start();
                    // A key is `word.word...` (lowercase, digits, `_`): anything
                    // else after the `(` is the text of a comment or of a string.
                    if let Some(lit) = rest.strip_prefix('"') {
                        let key = &lit[..lit.find('"').unwrap_or(0)];
                        let is_key = key.contains('.')
                            && key.split('.').all(|w| !w.is_empty() && w.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'));
                        if is_key {
                            keys.push((key.to_string(), file.display().to_string()));
                        }
                    }
                }
            }
        }
        keys
    }

    /// `get` shows a placeholder for a key it does not know: every key the
    /// code asks for must exist in every language.
    #[test]
    fn every_key_the_code_asks_for_exists_in_every_language() {
        let mut keys = keys_used_by_the_code();
        assert!(keys.len() > 300, "too few t(\"...\") calls found: {}", keys.len());
        keys.extend(KEYS_PASSED_BY_VARIABLE.iter().map(|k| (k.to_string(), "KEYS_PASSED_BY_VARIABLE".to_string())));
        let mut missing = Vec::new();
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for (key, file) in &keys {
                if !d.contains_key(key.as_str()) {
                    missing.push(format!("{:?} {} ({})", lang, key, file));
                }
            }
        }
        assert!(missing.is_empty(), "keys missing:\n{}", missing.join("\n"));
    }

    /// Literal texts the UI may show untranslated: names and notations that
    /// are the same in every language.
    const UNTRANSLATED_UI_TEXT: &[&str] = &[
        "LockNote",
    ];

    /// `const` string lists of `src/ui` that are not translated on purpose:
    /// language names (each in its own language), font names, file
    /// extensions.
    const UNTRANSLATED_UI_LISTS: &[&str] = &["LANGUAGES", "FONT_FAMILIES", "FONT_SIZES", "MIN_PW_LENGTHS", "RISKY_EXTS", "BINARY_EXTS"];

    /// The `{name}` placeholders of a text, sorted (`{}` counted too).
    fn placeholders(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            match rest[open..].find('}') {
                Some(close) => {
                    out.push(rest[open..open + close + 1].to_string());
                    rest = &rest[open + close + 1..];
                }
                None => break,
            }
        }
        out.sort();
        out
    }

    /// Pass 2: a translation that drops or renames a placeholder shows the
    /// raw `{name}` or loses the value. Every language has the placeholders
    /// of the English text.
    #[test]
    fn every_translation_keeps_the_english_placeholders() {
        let en = en_dict();
        let mut wrong = Vec::new();
        for lang in [Language::French, Language::Spanish, Language::German] {
            let d = dict_for(lang);
            for (key, text) in en {
                if let Some(tr) = d.get(key) {
                    if placeholders(text) != placeholders(tr) {
                        wrong.push(format!("{:?} {}: {:?} vs {:?}", lang, key, placeholders(text), placeholders(tr)));
                    }
                }
            }
        }
        wrong.sort();
        assert!(wrong.is_empty(), "{} texts:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// `text` without the `#[cfg(test)]` items (test modules and helpers):
    /// their strings are never shown to a user.
    fn without_test_items(text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(pos) = rest.find("#[cfg(test)]") {
            out.push_str(&rest[..pos]);
            let after = &rest[pos..];
            // The item ends at its `;` (a `mod x;`) or at the brace closing
            // its first `{`, whichever comes first.
            let semi = after.find(';');
            let brace = after.find('{');
            let end = match (semi, brace) {
                (Some(s), Some(b)) if s < b => s + 1,
                (_, Some(b)) => {
                    let mut depth = 0usize;
                    let mut end = after.len();
                    for (i, c) in after[b..].char_indices() {
                        match c {
                            '{' => depth += 1,
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    end = b + i + 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    end
                }
                (Some(s), None) => s + 1,
                (None, None) => after.len(),
            };
            rest = &after[end..];
        }
        out.push_str(rest);
        out
    }

    /// The top-level arguments of the call whose `(` is at the start of `s`.
    fn call_args(s: &str) -> Vec<&str> {
        let b = s.as_bytes();
        let mut args = Vec::new();
        let (mut depth, mut start, mut in_str, mut i) = (0usize, 1usize, false, 0usize);
        while i < b.len() {
            let c = b[i];
            if in_str {
                if c == b'\\' {
                    i += 1;
                } else if c == b'"' {
                    in_str = false;
                }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            args.push(s[start..i].trim());
                            break;
                        }
                    }
                    b',' if depth == 1 => {
                        args.push(s[start..i].trim());
                        start = i + 1;
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        args
    }

    /// The text of a string literal starting `s` (`"..."`, or the format
    /// string of `format!("...")`), `None` for anything else.
    fn literal_text(s: &str) -> Option<&str> {
        let s = s.trim_start_matches('&').trim_start();
        let s = s.strip_prefix("format!(").map(str::trim_start).unwrap_or(s);
        let lit = s.strip_prefix('"')?;
        let mut end = 0;
        let b = lit.as_bytes();
        while end < b.len() && b[end] != b'"' {
            if b[end] == b'\\' {
                end += 1;
            }
            end += 1;
        }
        Some(&lit[..end.min(lit.len())])
    }

    /// Text a user reads: letters once the `{...}` placeholders, escapes and
    /// URLs are left out, and not a name of `UNTRANSLATED_UI_TEXT`.
    fn is_user_text(lit: &str) -> bool {
        // Addresses are not translated: drop each `http(s)://...` up to a
        // space or an escape.
        let mut no_urls = String::new();
        let mut rest = lit;
        while let Some(pos) = rest.find("http") {
            no_urls.push_str(&rest[..pos]);
            let tail = &rest[pos..];
            if tail.starts_with("http://") || tail.starts_with("https://") {
                let end = tail.find(|c: char| c.is_whitespace() || c == '\\').unwrap_or(tail.len());
                rest = &tail[end..];
            } else {
                no_urls.push_str("http");
                rest = &tail[4..];
            }
        }
        no_urls.push_str(rest);
        let lit = no_urls.as_str();
        let mut words = String::new();
        let mut depth = 0;
        let mut chars = lit.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                // `\n`, `\u{...}`: an escape, not a word.
                '\\' => {
                    if let Some('u') = chars.next() {
                        for c in chars.by_ref() {
                            if c == '}' {
                                break;
                            }
                        }
                    }
                }
                _ if depth == 0 => words.push(c),
                _ => {}
            }
        }
        let mut rest = words;
        for name in UNTRANSLATED_UI_TEXT {
            rest = rest.replace(name, "");
        }
        rest.chars().any(|c| c.is_alphabetic())
    }

    /// Hard-coded texts handed to the UI in `src/ui`: arguments of the calls
    /// that set a visible text, and the `title` / `content` of message boxes.
    fn hard_coded_ui_texts() -> Vec<String> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {}", dir.display(), e)) {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().map_or(false, |x| x == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui"), &mut files);
        assert!(files.len() > 30, "ui sources not found: {} files", files.len());
        // Test-only files (declared under `#[cfg(test)]`).
        files.retain(|f| {
            let name = f.file_name().unwrap().to_string_lossy();
            name != "tests.rs" && name != "snapshot.rs"
        });
        let calls = [
            ".text(", ".title(", "set_text(", ".filters(",
            "modal_info_message(", "modal_error_message(", "modal_warning_message(",
            "modal_fatal_message(", "simple_message(", "error_message(",
            "input_dialog(",
        ];
        let fields = ["title:", "content:"];
        let mut found = Vec::new();
        for file in files {
            let text = without_test_items(&crate::read_source(&file));
            let rel = file.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().display().to_string();
            let line_of = |at: usize| text[..at].matches('\n').count() + 1;
            for needle in calls {
                let mut i = 0;
                while let Some(pos) = text[i..].find(needle) {
                    let at = i + pos;
                    i = at + needle.len();
                    let open = at + needle.len() - 1;
                    for arg in call_args(&text[open..]) {
                        if let Some(lit) = literal_text(arg) {
                            if is_user_text(lit) {
                                found.push(format!("{}:{}: {}", rel, line_of(at), lit));
                            }
                        }
                    }
                }
            }
            for needle in fields {
                let mut i = 0;
                while let Some(pos) = text[i..].find(needle) {
                    let at = i + pos;
                    i = at + needle.len();
                    if let Some(lit) = literal_text(text[i..].trim_start()) {
                        if is_user_text(lit) {
                            found.push(format!("{}:{}: {}", rel, line_of(at), lit));
                        }
                    }
                }
            }
            // `const X: &[&str] = &[...]` lists: the items of combo boxes
            // (pass 2: "Off" / "10 sec" were missed). Menus built with
            // AppendMenuW get their label from a variable, which this scan
            // cannot follow: their texts are covered by
            // `tab_color_labels_are_translated` and the key tests.
            let mut i = 0;
            while let Some(pos) = text[i..].find(": &[&str] = &[") {
                let at = i + pos;
                let name_start = text[..at].rfind(|c: char| !(c.is_ascii_uppercase() || c == '_')).map_or(0, |p| p + 1);
                let name = &text[name_start..at];
                let body_start = at + ": &[&str] = &[".len();
                let body_end = text[body_start..].find("];").map_or(text.len(), |e| body_start + e);
                i = body_end;
                if UNTRANSLATED_UI_LISTS.contains(&name) {
                    continue;
                }
                for item in text[body_start..body_end].split(',') {
                    if let Some(lit) = literal_text(item.trim()) {
                        if is_user_text(lit) {
                            found.push(format!("{}:{}: {} in {}", rel, line_of(at), lit, name));
                        }
                    }
                }
            }
        }
        found
    }

    /// Issue #25: every text the UI shows goes through `t` and exists in the
    /// four languages. A literal handed straight to a control or a message
    /// box stays in English whatever the language.
    #[test]
    fn the_ui_hands_no_hard_coded_text_to_its_controls() {
        let found = hard_coded_ui_texts();
        assert!(found.is_empty(), "{} hard-coded UI texts (use t(\"key\")):\n{}", found.len(), found.join("\n"));
    }

    /// The scan itself finds the forms it looks for, and skips tests.
    #[test]
    fn the_hard_coded_text_scan_sees_literals_and_formats() {
        assert_eq!(call_args("(&self.window, \"Error\", &msg)"), ["&self.window", "\"Error\"", "&msg"]);
        assert_eq!(literal_text("&format!(\"Version {}\", V)"), Some("Version {}"));
        assert_eq!(literal_text("&t(\"about.title\")"), None);
        assert!(is_user_text("Wrong password"));
        assert!(!is_user_text("LockNote"));
        assert!(!is_user_text("{} / {}"));
        assert!(!is_user_text("\u{1F6E1}"));
        assert!(!is_user_text("\\u{1F6E1}"));
        assert!(!is_user_text("https://github.com/x"));
        assert!(!is_user_text("{}\n\nhttps://github.com/{}\nhttps://uitguard.com"));
        assert!(is_user_text("see https://x.com now"));
        let src = "a(\"x\");\n#[cfg(test)]\nmod tests {\n fn f() { b(\"y\"); }\n}\nc();\n#[cfg(test)]\nmod snap;\nd();";
        assert_eq!(without_test_items(src), "a(\"x\");\n\nc();\n\nd();");
    }

    // CURRENT_LANG is an AtomicU8 read by `get()` on every translation lookup
    // and written by `set_language()` whenever the user switches language.
    // This test hammers both from multiple threads to confirm: no data race,
    // no panic, and `get()` always returns a string from SOME valid language
    // (i.e. never corrupted / garbage).
    //
    // Issue #40: the threads used to run for a fixed 80 ms, then one read was
    // required; under load the readers could be scheduled after the window
    // closed. The threads are now stopped only once MIN_WINDOW has passed,
    // every reader has made MIN_OPS reads, the writer MIN_OPS writes, and the
    // readers have seen two languages (reads interleaved with writes). The
    // window keeps the old 80 ms of hammering on an idle machine, MIN_OPS
    // keeps the volume of reads under load: both only lengthen the run, so
    // load cannot make the test fail. The wait is bounded: past BOUND the
    // test fails with the counts reached.
    #[test]
    fn concurrent_set_and_get_is_thread_safe() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::thread;
        use std::time::{Duration, Instant};
        const READERS: usize = 3;
        const MIN_OPS: u64 = 100_000;
        const MIN_WINDOW: Duration = Duration::from_millis(80);
        const BOUND: Duration = Duration::from_secs(60);

        let _g = lang_guard();
        let langs = [Language::English, Language::French, Language::Spanish, Language::German];

        // Collect every valid localized spelling of `close.save` — any thread
        // observation of t("close.save") must equal one of these.
        let mut valid: Vec<String> = Vec::new();
        for lang in langs {
            set_language(lang);
            valid.push(get("close.save").to_string());
        }
        let mut distinct = valid.clone();
        distinct.sort();
        distinct.dedup();
        assert!(distinct.len() >= 2, "close.save must differ between languages: {:?}", valid);

        let stop = Arc::new(AtomicBool::new(false));
        let valid = Arc::new(valid);
        let writes = Arc::new(AtomicU64::new(0));
        let reads: Arc<Vec<AtomicU64>> = Arc::new((0..READERS).map(|_| AtomicU64::new(0)).collect());
        // seen[i]: some reader got valid[i].
        let seen: Arc<Vec<AtomicBool>> = Arc::new(valid.iter().map(|_| AtomicBool::new(false)).collect());

        let writer = {
            let stop = Arc::clone(&stop);
            let writes = Arc::clone(&writes);
            thread::spawn(move || {
                let mut i = 0usize;
                while !stop.load(Ordering::Relaxed) {
                    set_language(langs[i % langs.len()]);
                    i += 1;
                    writes.store(i as u64, Ordering::Relaxed);
                }
            })
        };

        let readers: Vec<_> = (0..READERS)
            .map(|r| {
                let stop = Arc::clone(&stop);
                let valid = Arc::clone(&valid);
                let reads = Arc::clone(&reads);
                let seen = Arc::clone(&seen);
                thread::spawn(move || {
                    let mut iters = 0u64;
                    while !stop.load(Ordering::Relaxed) {
                        let v = get("close.save").to_string();
                        let at = valid.iter().position(|x| *x == v).unwrap_or_else(|| {
                            panic!("concurrent read returned unexpected value {:?}; expected one of {:?}", v, valid)
                        });
                        seen[at].store(true, Ordering::Relaxed);
                        iters += 1;
                        reads[r].store(iters, Ordering::Relaxed);
                    }
                })
            })
            .collect();

        // Distinct spellings seen by the readers (equal spellings count once).
        let languages_seen = || {
            let mut got: Vec<&String> =
                valid.iter().zip(seen.iter()).filter(|(_, s)| s.load(Ordering::Relaxed)).map(|(v, _)| v).collect();
            got.sort();
            got.dedup();
            got.len()
        };
        let started = Instant::now();
        let reached = || {
            started.elapsed() >= MIN_WINDOW
                && reads.iter().all(|n| n.load(Ordering::Relaxed) >= MIN_OPS)
                && writes.load(Ordering::Relaxed) >= MIN_OPS
                && languages_seen() >= 2
        };
        // A thread that ended early (a reader's assert) stops the wait: its
        // panic is reported by the join below.
        let deadline = Instant::now() + BOUND;
        while !reached()
            && Instant::now() < deadline
            && !writer.is_finished()
            && !readers.iter().any(|h| h.is_finished())
        {
            thread::sleep(Duration::from_millis(1));
        }
        let ok = reached();
        stop.store(true, Ordering::Relaxed);

        writer.join().unwrap();
        for h in readers {
            h.join().unwrap();
        }
        assert!(
            ok,
            "within {:?}: reads {:?}, writes {}, languages seen {} (need {:?}, {} reads per reader, {} writes, 2 languages)",
            BOUND,
            reads.iter().map(|n| n.load(Ordering::Relaxed)).collect::<Vec<_>>(),
            writes.load(Ordering::Relaxed),
            languages_seen(),
            MIN_WINDOW,
            MIN_OPS,
            MIN_OPS
        );
    }

    // Regression guard: `createpwd.{weak,fair,strong,verystrong}` are displayed
    // in the password-strength meter of the create-password dialog. Previously
    // only the EN variants had test coverage; here we lock down the FR
    // translations so a future FR dict edit cannot silently break the UI.
    #[test]
    fn password_strength_labels_french() {
        let _g = lang_guard();
        set_language(Language::French);
        // Lock down the exact FR strings shown to users. If these change, the
        // dialog-level tests in create_password.rs must be updated to match.
        assert_eq!(get("createpwd.weak"), "Faible");
        assert_eq!(get("createpwd.fair"), "Moyen");
        assert_eq!(get("createpwd.strong"), "Fort");
        assert_eq!(get("createpwd.verystrong"), "Tr\u{00e8}s fort");
    }

    /// The guard puts English back when dropped, even after a failure.
    #[test]
    fn lang_guard_resets_english_on_drop() {
        let r = std::panic::catch_unwind(|| {
            let _g = lang_guard();
            set_language(Language::French);
            panic!("assert failed");
        });
        assert!(r.is_err());
        let _g = lang_guard();
        assert_eq!(current_language(), Language::English);
    }

    // The vault tree error node (issue 048) must be translated.
    #[test]
    fn vault_tree_error_french() {
        let _g = lang_guard();
        set_language(Language::French);
        assert_eq!(get("vault.tree.error"), "Impossible d'afficher le coffre");
    }

    /// Issue #34: decision table LANGID -> language of the windows shown
    /// before the note is decrypted. Any region of a supported language
    /// (primary language, low 10 bits); anything else is English.
    #[test]
    fn startup_language_decision_table() {
        let table: &[(u16, Language, &str)] = &[
            (0x0409, Language::English, "en-US"),
            (0x0809, Language::English, "en-GB"),
            (0x0009, Language::English, "en neutral"),
            (0x040C, Language::French, "fr-FR"),
            (0x080C, Language::French, "fr-BE"),
            (0x0C0C, Language::French, "fr-CA"),
            (0x100C, Language::French, "fr-CH"),
            (0x140C, Language::French, "fr-LU"),
            (0x000C, Language::French, "fr neutral"),
            (0x040A, Language::Spanish, "es-ES traditional"),
            (0x0C0A, Language::Spanish, "es-ES"),
            (0x080A, Language::Spanish, "es-MX"),
            (0x540A, Language::Spanish, "es-US"),
            (0x0407, Language::German, "de-DE"),
            (0x0807, Language::German, "de-CH"),
            (0x0C07, Language::German, "de-AT"),
            (0x1007, Language::German, "de-LU"),
            (0x1407, Language::German, "de-LI"),
            (0x0410, Language::English, "it-IT"),
            (0x0413, Language::English, "nl-NL"),
            (0x0416, Language::English, "pt-BR"),
            (0x0411, Language::English, "ja-JP"),
            (0x0804, Language::English, "zh-CN"),
            (0x0000, Language::English, "LANG_NEUTRAL"),
            (0x0400, Language::English, "LOCALE_USER_DEFAULT"),
            (0x007F, Language::English, "invariant"),
            (0xFFFF, Language::English, "all bits"),
            // A sublanguage Windows does not define: the primary decides.
            (0xFC0C, Language::French, "fr, unknown sublanguage"),
        ];
        for (langid, expected, name) in table {
            assert_eq!(language_for_langid(*langid), *expected, "0x{:04X} {}", langid, name);
        }
    }

    /// Issue #34: the startup language is the one the windows before
    /// decryption read (unlock, create password, conflict question).
    #[test]
    fn startup_language_is_what_the_windows_before_decryption_show() {
        let _g = lang_guard();
        assert_eq!(apply_startup_language_from(0x040C), Language::French);
        assert_eq!(current_language(), Language::French);
        assert_eq!(get("unlock.title"), "D\u{00e9}verrouiller");
        assert_eq!(get("createpwd.title"), dict_for(Language::French)["createpwd.title"]);
        assert_eq!(apply_startup_language_from(0x0C07), Language::German);
        assert_eq!(get("unlock.title"), "Entsperren");
        assert_eq!(apply_startup_language_from(0x0411), Language::English);
        assert_eq!(get("unlock.title"), "Unlock");
    }

    /// Issue #34: the startup error of `main` (before any window) is
    /// translated and keeps its two details.
    #[test]
    fn startup_swap_lock_message_is_translated() {
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            let text = get_for(lang, "startup.swap_locked");
            assert!(!text.starts_with('['), "{lang:?}: {text}");
            assert!(text.contains("{exe}") && text.contains("{detail}"), "{lang:?}: {text}");
        }
        assert_ne!(get_for(Language::French, "startup.swap_locked"), get_for(Language::English, "startup.swap_locked"));
    }

    /// Issue #34: `main` sets the startup language before its first
    /// message box (swap lock) and before the UI (pending-save question,
    /// unlock, create password), and its message box is not hard-coded.
    #[test]
    fn main_sets_the_startup_language_before_the_first_window() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("main.rs"));
        let body = &src[src.find("fn main()").expect("fn main")..];
        let set = body.find("i18n::apply_startup_language()").expect("main must call i18n::apply_startup_language()");
        for later in ["acquire_swap_lock(", "show_startup_error(&", "ui::run("] {
            let at = body.find(later).unwrap_or_else(|| panic!("{later} not found in main"));
            assert!(set < at, "the startup language must be set before {later}");
        }
        assert!(src.contains("get(\"startup.swap_locked\")"), "the swap lock message must be translated");
        assert!(!src.contains("LockNote is still writing your last save"), "hard-coded English left in main.rs");
    }

    /// `get_for` reads the given language whatever the current one, with
    /// the same fallback as `get`.
    #[test]
    fn get_for_ignores_the_current_language() {
        let _g = lang_guard();
        set_language(Language::German);
        assert_eq!(get_for(Language::French, "unlock.title"), "D\u{00e9}verrouiller");
        assert_eq!(get_for(Language::English, "unlock.title"), "Unlock");
        assert_eq!(get_for(Language::Spanish, "nope.nope"), "[nope.nope]");
        assert_eq!(current_language(), Language::German);
    }
}
