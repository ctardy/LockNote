// locknote-cli — command line of LockNote (docs/SPEC.md §10f).
//
// A console program: it reads its arguments and the value, then asks a
// LockNote.exe process (the open session, or one it starts in command mode)
// to do the work. It never reads, decrypts or writes a note itself.
//
// Built from the application's own modules, as the swap helper is: the
// texts (`features::i18n`) and the command line (`features::cli`), under a
// `features` module so their `crate::features::…` paths hold here too.

mod features {
    #[allow(dead_code)]
    #[path = "../../features/i18n/mod.rs"]
    pub mod i18n;

    #[allow(dead_code)]
    #[path = "../../features/cli/mod.rs"]
    pub mod cli;
}

// Shared with the application: the name of an exe's swap lock.
#[allow(dead_code)]
#[path = "../storage/swap_common.rs"]
mod swap_common;

fn main() {
    // Help and messages in the Windows display language (the note's own
    // language is unknown before decryption). Not `apply_startup_language`:
    // its log line would land in the caller's stderr with every message.
    let langid = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    features::i18n::set_language(features::i18n::language_for_langid(langid));
    // `args_os`: an argument that is not Unicode is refused as an unknown
    // option (usage error), never read with replacement characters (they
    // would end up in a secret's name) nor a panic.
    let mut args: Vec<String> = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(a) => args.push(a),
            Err(bad) => {
                let e = features::cli::UsageError::UnknownOption(bad.to_string_lossy().into_owned());
                eprintln!("{}", e.message());
                std::process::exit(features::cli::exit::USAGE);
            }
        }
    }
    let code = features::cli::client::run(&args, &swap_common::swap_lock_name);
    std::process::exit(code);
}
