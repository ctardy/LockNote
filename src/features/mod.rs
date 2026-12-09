// Feature modules (those of the former Pro edition, always built since 2.0)

// Reserved markers of the payload and the escaping shared by every block
// that holds user text (issue 050).
pub mod markers;

pub mod tabs;

// Lines of a text as the editor shows them: the one line-break definition
// shared by the line commands (V2: a form feed ends a line).
pub mod text_lines;

// Edit > Lines: sort, remove duplicates, join, trim (pure transforms).
pub mod line_ops;

// Edit > Convert Case: UPPERCASE, lowercase, Title Case (pure transforms).
pub mod case_convert;

pub mod vault;

// Stored prompts, copied from the Prompts panel (issue 058).
pub mod prompts;

pub mod totp;

// Show a TOTP key or a vault secret as a QR code (issue 031): matrix,
// layout and the rectangles the dialog paints.
pub mod qr_export;

pub mod compression;

pub mod i18n;

pub mod autolock;

pub mod clipboard_guard;

pub mod autosave;

pub mod hotkey;

pub mod snapshots;

pub mod attachments;

pub mod stego;

pub mod ssh_keys;

// OpenBao / Vault KV v2 sync (read only): Tools > Sync with OpenBao...
pub mod openbao;

// Command line (locknote-cli, §10f): arguments, help, channel format.
// Shared with src/bin/locknote_cli.rs, which uses the client half of it.
#[allow(dead_code)]
pub mod cli;

// A secret added from the command line: rules and the change of a note.
pub mod vault_add;

// Password generator (Tools menu and the vault's secret dialog).
pub mod passgen;

// Persistence lock — autosave/autolock/unlock all coordinate writes via a
// single mutex.
pub mod persistence_lock;

// Session state (active tab + caret line); the block is
// optional and absence is treated as "no prior session".
pub mod session_state;

// The decrypted note payload: `compose` builds it (save), `parse_payload`
// takes it apart (startup + unlock).
pub mod payload;

// Duress password: the two-slot payload (a second password opens a decoy).
pub mod duress;

// Full backup (export / import of tabs, vault, snapshots, attachments, settings).
pub mod backup;

// Automatic safety backups before an import or an update, with a retention
// policy, see auto_backup/mod.rs.
pub mod auto_backup;
// Cloud backup folder: rotating full backups for a sync client (docs/SPEC.md §10g).
pub mod cloud_backup;

// Import log: one line per import step (no secrets), see import_log/mod.rs.
pub mod import_log;

// Markdown headings of a tab, for Edit > Go to Heading (Ctrl+Shift+O).
pub mod outline;

// Markdown preview of a tab (View > Markdown Preview, Ctrl+Shift+M): the
// pure renderer, see markdown.rs.
pub mod markdown;

// Line diff of a tab against its last save, for Tab > Compare with Last Save.
pub mod line_diff;
