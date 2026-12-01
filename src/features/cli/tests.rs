// Acceptance tests of docs/SPEC.md §10f, shared part (arguments, help,
// name and value rules).

use super::*;
use crate::features::i18n::{set_language, test_support::lang_guard, Language};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

const LANGS: [Language; 4] = [Language::English, Language::French, Language::Spanish, Language::German];

// ── LockNote.exe ──

#[test]
fn the_exe_opens_normally_without_arguments_or_with_file_paths() {
    assert_eq!(parse_exe_args(&args(&[])), ExeStart::Normal);
    assert_eq!(parse_exe_args(&args(&[r"C:\notes\todo.txt"])), ExeStart::Normal);
    assert_eq!(parse_exe_args(&args(&[r"C:\a.txt", r"\\nas\share\b.txt"])), ExeStart::Normal);
}

#[test]
fn the_exe_knows_help_version_and_the_command_server() {
    for h in ["/?", "-?", "-h", "--help", "help"] {
        assert_eq!(parse_exe_args(&args(&[h])), ExeStart::Help, "{h}");
    }
    assert_eq!(parse_exe_args(&args(&["--version"])), ExeStart::Version);
    assert_eq!(parse_exe_args(&args(&["--command-server"])), ExeStart::CommandServer);
}

#[test]
fn the_exe_refuses_an_option_it_does_not_know() {
    assert_eq!(parse_exe_args(&args(&["--frobnicate"])), ExeStart::Unknown("--frobnicate".into()));
    assert_eq!(parse_exe_args(&args(&["/x"])), ExeStart::Unknown("/x".into()));
    assert_eq!(parse_exe_args(&args(&[r"C:\a.txt", "-v"])), ExeStart::Unknown("-v".into()));
    // The command server takes nothing more.
    assert_eq!(parse_exe_args(&args(&["--command-server", "x"])), ExeStart::Unknown("x".into()));
}

// ── locknote-cli ──

fn add(name: &str, category: &str, source: Source, exe: Option<&str>) -> CliCommand {
    CliCommand::VaultAdd(AddArgs { exe: exe.map(str::to_string), name: name.into(), category: category.into(), source })
}

#[test]
fn vault_add_reads_its_options_in_any_order() {
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--name", "vm_example_pwd", "--category", "General", "--generate"])),
        Ok(add("vm_example_pwd", "General", Source::Generate, None))
    );
    assert_eq!(
        parse_cli_args(&args(&["--exe", r"Y:\x\LockNote.exe", "vault", "add", "--stdin", "--category", "Cloud", "--name", "k"])),
        Ok(add("k", "Cloud", Source::Stdin, Some(r"Y:\x\LockNote.exe")))
    );
    // A name with spaces arrives as one argument.
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--name", "my key", "--category", "API Keys", "--generate"])),
        Ok(add("my key", "API Keys", Source::Generate, None))
    );
}

#[test]
fn vault_add_needs_exactly_one_source() {
    assert_eq!(parse_cli_args(&args(&["vault", "add", "--name", "a", "--category", "General"])), Err(UsageError::Source));
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--name", "a", "--category", "General", "--generate", "--stdin"])),
        Err(UsageError::Source)
    );
}

#[test]
fn usage_errors_name_what_is_wrong() {
    assert_eq!(parse_cli_args(&args(&[])), Err(UsageError::NoCommand));
    assert_eq!(parse_cli_args(&args(&["list"])), Err(UsageError::UnknownCommand("list".into())));
    assert_eq!(parse_cli_args(&args(&["vault", "get"])), Err(UsageError::UnknownCommand("vault get".into())));
    assert_eq!(parse_cli_args(&args(&["vault"])), Err(UsageError::Missing("vault add")));
    assert_eq!(parse_cli_args(&args(&["vault", "add", "--value", "x"])), Err(UsageError::UnknownOption("--value".into())));
    assert_eq!(parse_cli_args(&args(&["vault", "add", "--name"])), Err(UsageError::MissingValue("--name".into())));
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--name", "--generate"])),
        Err(UsageError::MissingValue("--name".into()))
    );
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--name", "a", "--name", "b"])),
        Err(UsageError::Repeated("--name".into()))
    );
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--generate", "--generate"])),
        Err(UsageError::Repeated("--generate".into()))
    );
    assert_eq!(
        parse_cli_args(&args(&["vault", "add", "--category", "General", "--generate"])),
        Err(UsageError::Missing("--name"))
    );
    assert_eq!(parse_cli_args(&args(&["vault", "add", "--name", "a", "--generate"])), Err(UsageError::Missing("--category")));
}

/// The value is never accepted as an argument: there is no option for it,
/// and a stray word is an unknown command.
#[test]
fn a_value_is_never_accepted_as_an_argument() {
    let r = parse_cli_args(&args(&["vault", "add", "--name", "a", "--category", "General", "s3cret!"]));
    assert_eq!(r, Err(UsageError::UnknownCommand("vault add s3cret!".into())));
    assert!(!OPTIONS.iter().any(|o| o.contains("value") || o.contains("password")));
}

#[test]
fn help_and_version_are_recognised_everywhere() {
    for h in ["/?", "-?", "-h", "--help", "help"] {
        assert_eq!(parse_cli_args(&args(&[h])), Ok(CliCommand::Help(HelpTopic::General)), "{h}");
        assert_eq!(parse_cli_args(&args(&["vault", "add", h])), Ok(CliCommand::Help(HelpTopic::VaultAdd)), "{h}");
    }
    // Help wins over missing options.
    assert_eq!(parse_cli_args(&args(&["vault", "add", "--name", "a", "--help"])), Ok(CliCommand::Help(HelpTopic::VaultAdd)));
    assert_eq!(parse_cli_args(&args(&["--version"])), Ok(CliCommand::Version));
}

#[test]
fn the_help_names_every_command_option_and_exit_code_in_every_language() {
    let _g = lang_guard();
    for lang in LANGS {
        set_language(lang);
        let general = help_text(HelpTopic::General);
        let add = help_text(HelpTopic::VaultAdd);
        for text in [&general, &add] {
            assert!(!text.contains("[cli."), "{lang:?}: missing key: {text}");
            assert!(text.contains(env!("CARGO_PKG_VERSION")), "{lang:?}: version");
            assert!(!text.contains('{'), "{lang:?}: placeholder left: {text}");
        }
        for c in COMMANDS {
            assert!(general.contains(c), "{lang:?}: command {c}");
        }
        for o in OPTIONS {
            assert!(general.contains(o), "{lang:?}: option {o} in the general help");
        }
        for o in ["--exe", "--name", "--category", "--generate", "--stdin"] {
            assert!(add.contains(o), "{lang:?}: option {o} in the vault add help");
        }
        for code in ["0", "2", "3", "4", "5", "6"] {
            assert!(general.contains(&format!(" {code} ")), "{lang:?}: exit code {code}");
        }
        assert!(general.contains("vault add --name vm_example_pwd --category General --generate"), "{lang:?}: example");
        assert!(add.contains("$OutputEncoding = [Text.UTF8Encoding]::new($false)"), "{lang:?}: PowerShell line");
    }
}

#[test]
fn the_exe_texts_name_the_cli_and_the_option() {
    let _g = lang_guard();
    for lang in LANGS {
        set_language(lang);
        let help = exe_help_text();
        assert!(help.contains("locknote-cli.exe /?") && help.contains(env!("CARGO_PKG_VERSION")), "{lang:?}: {help}");
        let unknown = exe_unknown_text("--frobnicate");
        assert!(unknown.contains("--frobnicate") && unknown.contains("locknote-cli.exe /?"), "{lang:?}: {unknown}");
    }
}

#[test]
fn every_usage_error_has_a_message_and_the_help_line() {
    let _g = lang_guard();
    let all = [
        UsageError::NoCommand,
        UsageError::UnknownCommand("x".into()),
        UsageError::UnknownOption("--x".into()),
        UsageError::MissingValue("--name".into()),
        UsageError::Repeated("--name".into()),
        UsageError::Missing("--name"),
        UsageError::Source,
    ];
    for lang in LANGS {
        set_language(lang);
        for e in &all {
            let m = e.message();
            assert!(!m.contains("[cli.") && !m.contains('{'), "{lang:?} {e:?}: {m}");
            assert!(m.contains("locknote-cli /?"), "{lang:?} {e:?}: {m}");
        }
    }
}

// ── Name ──

#[test]
fn a_name_is_trimmed_and_checked() {
    assert_eq!(check_name("  vm_example_pwd "), Ok("vm_example_pwd".into()));
    assert_eq!(check_name("Gmail / perso"), Ok("Gmail / perso".into()));
    assert_eq!(check_name("   "), Err(NameError::Empty));
    assert_eq!(check_name(&"a".repeat(200)), Ok("a".repeat(200)));
    assert_eq!(check_name(&"é".repeat(201)), Err(NameError::TooLong));
    for (bad, c) in [("a\u{E0041}b", '\u{E0041}'), ("a\u{2028}b", '\u{2028}'), ("a\u{034F}b", '\u{034F}'), ("a\u{FE0F}b", '\u{FE0F}'), ("a\u{3164}b", '\u{3164}'), ("a]b", ']'), ("a[b", '['), ("a\nb", '\n'), ("a\rb", '\r'), ("a\tb", '\t'), ("a\u{202E}b", '\u{202E}'), ("a\u{200B}b", '\u{200B}')] {
        assert_eq!(check_name(bad), Err(NameError::Forbidden(c)), "{bad:?}");
    }
}

// ── Value ──

fn bytes(s: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(s.to_vec())
}

#[test]
fn exactly_one_trailing_line_break_is_removed_from_stdin() {
    assert_eq!(value_from_stdin(bytes(b"p@ss\n")).unwrap().as_str(), "p@ss");
    assert_eq!(value_from_stdin(bytes(b"p@ss\r\n")).unwrap().as_str(), "p@ss");
    assert_eq!(value_from_stdin(bytes(b"p@ss")).unwrap().as_str(), "p@ss");
    // Only one: a line break left at the end is part of the value (the
    // vault reads it back, `vault::tests::values_read_back_exactly`).
    for (left, value) in [(&b"p@ss\n\n"[..], "p@ss\n"), (b"p@ss\r", "p@ss\r"), (b"p@ss\r\r\n", "p@ss\r"), (b"\n\n", "\n"), (b"\r", "\r"), (b"\r\n\r\n", "\r\n")] {
        assert_eq!(value_from_stdin(bytes(left)).unwrap().as_str(), value, "{left:?}");
    }
    assert_eq!(check_value_bytes(b"x\n").unwrap().as_str(), "x\n");
    assert_eq!(check_value_bytes(b"x\r").unwrap().as_str(), "x\r");
    assert_eq!(value_from_stdin(bytes(b"line1\nline2\n")).unwrap().as_str(), "line1\nline2");
    assert_eq!(value_from_stdin(bytes(" éà ".as_bytes())).unwrap().as_str(), " éà ");
}

#[test]
fn a_category_is_trimmed_and_bounded() {
    assert_eq!(check_category("  General "), Some("General".into()));
    assert_eq!(check_category("  "), None);
    assert_eq!(check_category("Gen\neral"), None);
    assert_eq!(check_category(&"c".repeat(MAX_NAME_CHARS + 1)), None);
}

#[test]
fn a_bad_value_is_refused() {
    assert_eq!(value_from_stdin(bytes(b"")), Err(ValueError::Empty));
    assert_eq!(value_from_stdin(bytes(b"\n")), Err(ValueError::Empty));
    assert_eq!(value_from_stdin(bytes(b"\r\n")), Err(ValueError::Empty));
    assert_eq!(value_from_stdin(bytes(b"a\0b")), Err(ValueError::Nul));
    assert_eq!(value_from_stdin(bytes(b"\xff\xfe")), Err(ValueError::NotUtf8));
    let mut big = vec![b'a'; MAX_VALUE_BYTES];
    assert!(value_from_stdin(bytes(&big)).is_ok(), "the cap itself is accepted");
    big.push(b'\n');
    assert!(value_from_stdin(bytes(&big)).is_ok(), "the line break is not counted");
    big.pop();
    big.push(b'a');
    assert_eq!(value_from_stdin(bytes(&big)), Err(ValueError::TooLarge));
}

#[test]
fn the_value_cap_is_the_vault_readers_cap() {
    assert_eq!(MAX_VALUE_BYTES, crate::features::vault::MAX_SECRET_VALUE);
}

#[test]
fn every_name_and_value_error_has_a_message() {
    let _g = lang_guard();
    for lang in LANGS {
        set_language(lang);
        for m in [NameError::Empty.message(), NameError::TooLong.message(), NameError::Forbidden(']').message()]
            .into_iter()
            .chain([ValueError::Empty, ValueError::NotUtf8, ValueError::Nul, ValueError::TooLarge, ValueError::Console].iter().map(|e| e.message()))
        {
            assert!(!m.contains("[cli.") && !m.contains('{'), "{lang:?}: {m}");
        }
    }
}
