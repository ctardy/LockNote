// Command line (docs/SPEC.md §10f) — the part shared by `locknote-cli.exe`
// and `LockNote.exe`: arguments of both programs, help text, the request and
// answer format of the channel, the syntax rules of a secret's name and of a
// value read from standard input.
//
// Pure, apart from `win` (pipe, file identity, process checks). This module
// only uses `crate::features::i18n` and itself: `src/bin/locknote_cli.rs`
// builds it as it is (its own `features` module), without the rest of the
// application.

pub mod protocol;

#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub mod client;

use crate::features::i18n::get;
use zeroize::Zeroizing;

/// The argument that starts `LockNote.exe` in command mode (internal: only
/// `locknote-cli` passes it).
pub const COMMAND_SERVER_ARG: &str = "--command-server";

/// Ceiling on a secret's name, in characters (same as an OpenBao name).
pub const MAX_NAME_CHARS: usize = 200;

/// Ceiling on a value, in bytes: the vault reader's cap on one value
/// (`vault::MAX_SECRET_VALUE`, 1 MiB; a test keeps them equal).
pub const MAX_VALUE_BYTES: usize = 1024 * 1024;

/// Every option of `locknote-cli`, as typed (the help must name each one).
pub const OPTIONS: &[&str] = &["--exe", "--name", "--category", "--generate", "--stdin", "--help", "--version"];

/// Every command of `locknote-cli`, as typed.
pub const COMMANDS: &[&str] = &["vault add"];

/// Exit codes of `locknote-cli` (§10f "Exit codes").
pub mod exit {
    pub const OK: i32 = 0;
    pub const USAGE: i32 = 2;
    pub const REFUSED: i32 = 3;
    pub const CANCELLED: i32 = 4;
    pub const UNAVAILABLE: i32 = 5;
    pub const FAILED: i32 = 6;
}

// ---------------------------------------------------------------------------
// LockNote.exe arguments
// ---------------------------------------------------------------------------

/// What `LockNote.exe` does with its arguments, read before the
/// single-instance mutex.
#[derive(Debug, Clone, PartialEq)]
pub enum ExeStart {
    /// No argument, or only file paths (dropped on the exe, "Open with"):
    /// normal start, the paths ignored as up to 2.4.0.
    Normal,
    Help,
    Version,
    CommandServer,
    /// An option LockNote does not know: refused, the application not opened.
    Unknown(String),
}

fn is_help(arg: &str) -> bool {
    matches!(arg, "/?" | "-?" | "-h" | "--help" | "help")
}

fn looks_like_option(arg: &str) -> bool {
    arg.starts_with('-') || arg.starts_with('/')
}

/// `args` without the program name.
pub fn parse_exe_args(args: &[String]) -> ExeStart {
    let Some(first) = args.first() else { return ExeStart::Normal };
    if is_help(first) {
        return ExeStart::Help;
    }
    if first == "--version" {
        return ExeStart::Version;
    }
    if first == COMMAND_SERVER_ARG {
        return match args.get(1) {
            None => ExeStart::CommandServer,
            Some(extra) => ExeStart::Unknown(extra.clone()),
        };
    }
    match args.iter().find(|a| looks_like_option(a)) {
        Some(option) => ExeStart::Unknown(option.clone()),
        None => ExeStart::Normal,
    }
}

// ---------------------------------------------------------------------------
// locknote-cli arguments
// ---------------------------------------------------------------------------

/// Where the value of a new secret comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Drawn by LockNote with the note's generator options, never shown.
    Generate,
    /// Read from standard input.
    Stdin,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Generate => "generate",
            Source::Stdin => "stdin",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "generate" => Some(Source::Generate),
            "stdin" => Some(Source::Stdin),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AddArgs {
    /// `--exe`; `None`: `LockNote.exe` next to `locknote-cli.exe`.
    pub exe: Option<String>,
    pub name: String,
    pub category: String,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    General,
    VaultAdd,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliCommand {
    Help(HelpTopic),
    Version,
    VaultAdd(AddArgs),
}

#[derive(Debug, Clone, PartialEq)]
pub enum UsageError {
    NoCommand,
    UnknownCommand(String),
    UnknownOption(String),
    MissingValue(String),
    Repeated(String),
    Missing(&'static str),
    /// Both `--generate` and `--stdin`, or neither.
    Source,
}

impl UsageError {
    /// Message for stderr, followed by the help line.
    pub fn message(&self) -> String {
        let text = match self {
            UsageError::NoCommand => get("cli.usage.no_command").to_string(),
            UsageError::UnknownCommand(c) => get("cli.usage.unknown_command").replace("{arg}", c),
            UsageError::UnknownOption(o) => get("cli.usage.unknown_option").replace("{arg}", o),
            UsageError::MissingValue(o) => get("cli.usage.missing_value").replace("{arg}", o),
            UsageError::Repeated(o) => get("cli.usage.repeated").replace("{arg}", o),
            UsageError::Missing(o) => get("cli.usage.missing").replace("{arg}", o),
            UsageError::Source => get("cli.usage.source").to_string(),
        };
        format!("{}\n{}", text, get("cli.usage.see_help"))
    }
}

/// `args` without the program name.
pub fn parse_cli_args(args: &[String]) -> Result<CliCommand, UsageError> {
    let mut words: Vec<&str> = Vec::new();
    let mut exe = None;
    let mut name = None;
    let mut category = None;
    let mut generate = false;
    let mut stdin = false;
    let mut help = false;
    let mut version = false;

    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let arg = arg.as_str();
        if is_help(arg) {
            help = true;
            continue;
        }
        match arg {
            "--version" => version = true,
            "--generate" | "--stdin" => {
                let flag = if arg == "--generate" { &mut generate } else { &mut stdin };
                if *flag {
                    return Err(UsageError::Repeated(arg.to_string()));
                }
                *flag = true;
            }
            "--exe" | "--name" | "--category" => {
                let value = match it.next() {
                    Some(v) if !v.starts_with("--") => v.clone(),
                    _ => return Err(UsageError::MissingValue(arg.to_string())),
                };
                let slot = match arg {
                    "--exe" => &mut exe,
                    "--name" => &mut name,
                    _ => &mut category,
                };
                if slot.is_some() {
                    return Err(UsageError::Repeated(arg.to_string()));
                }
                *slot = Some(value);
            }
            _ if looks_like_option(arg) => return Err(UsageError::UnknownOption(arg.to_string())),
            _ => words.push(arg),
        }
    }

    let vault_add = match words.as_slice() {
        [] => false,
        ["vault", "add"] => true,
        ["vault"] => return Err(UsageError::Missing("vault add")),
        [first, ..] if *first != "vault" => return Err(UsageError::UnknownCommand(first.to_string())),
        other => return Err(UsageError::UnknownCommand(other.join(" "))),
    };

    if help {
        return Ok(CliCommand::Help(if vault_add { HelpTopic::VaultAdd } else { HelpTopic::General }));
    }
    if version && !vault_add {
        return Ok(CliCommand::Version);
    }
    if !vault_add {
        return Err(UsageError::NoCommand);
    }
    if version {
        return Err(UsageError::UnknownOption("--version".to_string()));
    }
    let name = name.ok_or(UsageError::Missing("--name"))?;
    let category = category.ok_or(UsageError::Missing("--category"))?;
    let source = match (generate, stdin) {
        (true, false) => Source::Generate,
        (false, true) => Source::Stdin,
        _ => return Err(UsageError::Source),
    };
    Ok(CliCommand::VaultAdd(AddArgs { exe, name, category, source }))
}

/// Help of `locknote-cli`, in the current language.
pub fn help_text(topic: HelpTopic) -> String {
    let key = match topic {
        HelpTopic::General => "cli.help.general",
        HelpTopic::VaultAdd => "cli.help.vault_add",
    };
    get(key).replace("{version}", env!("CARGO_PKG_VERSION"))
}

/// Text of `LockNote.exe /?` (a message box).
pub fn exe_help_text() -> String {
    get("cli.exe.help").replace("{version}", env!("CARGO_PKG_VERSION"))
}

/// Text of `LockNote.exe` given an option it does not know.
pub fn exe_unknown_text(option: &str) -> String {
    get("cli.exe.unknown").replace("{arg}", option)
}

// ---------------------------------------------------------------------------
// Name and value syntax
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum NameError {
    Empty,
    TooLong,
    Forbidden(char),
}

impl NameError {
    pub fn message(&self) -> String {
        match self {
            NameError::Empty => get("cli.name.empty").to_string(),
            NameError::TooLong => get("cli.name.too_long").replace("{max}", &MAX_NAME_CHARS.to_string()),
            NameError::Forbidden(c) => get("cli.name.forbidden").replace("{code}", &format!("U+{:04X}", *c as u32)),
        }
    }
}

/// A character that changes how a name is shown without being seen
/// (bidirectional controls, zero-width and other invisible format
/// characters). Also the rule of the OpenBao names (`openbao` calls it).
pub fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}

/// Characters a name may hold that show nothing, beyond
/// `is_invisible_format`: line and paragraph separators, the combining
/// grapheme joiner, Hangul fillers, Khmer and Mongolian invisible vowels and
/// selectors, variation selectors, musical format controls, other format
/// controls (Arabic, Syriac, Kaithi, Egyptian, shorthand), and the tag
/// characters (U+E0000-E007F), which can carry text hidden from the reader
/// but read by an AI agent.
pub fn is_hidden_in_name(c: char) -> bool {
    is_invisible_format(c)
        || matches!(
            c,
            '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{08E2}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FFA0}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

/// The name of a new secret, trimmed, or why it is refused: empty, over
/// `MAX_NAME_CHARS`, or holding `[`, `]` (they would break
/// `[SECRET:name:category]`), a control character or a character that shows
/// nothing (`is_hidden_in_name`).
pub fn check_name(name: &str) -> Result<String, NameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(NameError::TooLong);
    }
    if let Some(c) = name.chars().find(|&c| c == '[' || c == ']' || c.is_control() || is_hidden_in_name(c)) {
        return Err(NameError::Forbidden(c));
    }
    Ok(name.to_string())
}

/// A category as typed: trimmed, or `None` when it cannot name a category
/// of a note (empty, longer than a name may be, a control character).
pub fn check_category(category: &str) -> Option<String> {
    let category = category.trim();
    if category.is_empty() || category.chars().count() > MAX_NAME_CHARS || category.chars().any(char::is_control) {
        return None;
    }
    Some(category.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub enum ValueError {
    Empty,
    NotUtf8,
    Nul,
    TooLarge,
    /// Ends with `\n` or `\r` once the one trailing line break is removed:
    /// the vault would not read it back as sent (its reader drops one
    /// trailing line break, and `vault::write_block` adds none after a value
    /// that already ends with one).
    TrailingLineBreak,
    /// Standard input is a console: nothing was piped.
    Console,
}

impl ValueError {
    pub fn message(&self) -> String {
        match self {
            ValueError::Empty => get("cli.value.empty").to_string(),
            ValueError::NotUtf8 => get("cli.value.not_utf8").to_string(),
            ValueError::Nul => get("cli.value.nul").to_string(),
            ValueError::TooLarge => get("cli.value.too_large").replace("{max}", &(MAX_VALUE_BYTES / 1024).to_string()),
            ValueError::TrailingLineBreak => get("cli.value.trailing_break").to_string(),
            ValueError::Console => get("cli.value.console").to_string(),
        }
    }
}

/// The value read from standard input: UTF-8, exactly one trailing line
/// break (`\n` or `\r\n`) removed, not empty, no NUL, no line break left at
/// its end, at most `MAX_VALUE_BYTES`. The bytes are wiped on every way out.
pub fn value_from_stdin(bytes: Zeroizing<Vec<u8>>) -> Result<Zeroizing<String>, ValueError> {
    let mut end = bytes.len();
    if bytes[..end].ends_with(b"\r\n") {
        end -= 2;
    } else if bytes[..end].ends_with(b"\n") {
        end -= 1;
    }
    let body = &bytes[..end];
    if body.len() > MAX_VALUE_BYTES {
        return Err(ValueError::TooLarge);
    }
    check_value_bytes(body)
}

/// A value received on the channel: same rules, nothing removed.
pub fn check_value_bytes(body: &[u8]) -> Result<Zeroizing<String>, ValueError> {
    if body.is_empty() {
        return Err(ValueError::Empty);
    }
    if body.len() > MAX_VALUE_BYTES {
        return Err(ValueError::TooLarge);
    }
    if body.contains(&0) {
        return Err(ValueError::Nul);
    }
    if body.ends_with(b"\n") || body.ends_with(b"\r") {
        return Err(ValueError::TrailingLineBreak);
    }
    match std::str::from_utf8(body) {
        Ok(s) => Ok(Zeroizing::new(s.to_string())),
        Err(_) => Err(ValueError::NotUtf8),
    }
}

#[cfg(test)]
mod tests;
