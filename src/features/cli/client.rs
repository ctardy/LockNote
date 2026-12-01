// `locknote-cli` (docs/SPEC.md §10f): reads the arguments and the value,
// finds the LockNote process that will do the work ("Choice of the
// server"), sends the request and turns the answer into an exit code.
//
// Never reads, decrypts or writes a note, never prints a value. Built in
// `src/bin/locknote_cli.rs` with `i18n` and this module only.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::protocol::{self, Answer, Request, Status};
use super::win::{self, Connect, PipeClient};
use super::{exit, AddArgs, CliCommand, Source, ValueError};
use crate::features::i18n::get;
use zeroize::Zeroizing;

/// Longest wait for a LockNote that is starting, closing, being swapped or
/// serving another command (`swap_common::SWAP_LOCK_WAIT`); a command server
/// this client starts gets the same time again for its pipe.
pub const SERVER_WAIT: Duration = Duration::from_secs(60);

/// Pause between two looks for the pipe.
const POLL: Duration = Duration::from_millis(250);

/// What the client does when it looks for the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The pipe of this exe answered.
    Send,
    /// This exe is starting, closing, being swapped, or its pipe serves
    /// another command: wait for it.
    Wait,
    /// Another LockNote holds the single-instance mutex.
    OtherCopy,
    /// No LockNote at all: start `<exe> --command-server`.
    Start,
}

/// §10f "Choice of the server", steps 1 to 4.
pub fn route(pipe: PipeState, swap_lock_exists: bool, instance_exists: bool) -> Route {
    if pipe == PipeState::Open {
        Route::Send
    } else if pipe == PipeState::Busy || swap_lock_exists {
        Route::Wait
    } else if instance_exists {
        Route::OtherCopy
    } else {
        Route::Start
    }
}

/// What a look for the pipe found (`win::Connect` without the handle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeState {
    Open,
    Missing,
    Busy,
}

/// Run `locknote-cli` with `args` (without the program name); returns the
/// exit code. `swap_lock_name` is `swap_common::swap_lock_name`.
pub fn run(args: &[String], swap_lock_name: &dyn Fn(&Path) -> String) -> i32 {
    let command = match super::parse_cli_args(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}", e.message());
            return exit::USAGE;
        }
    };
    match command {
        CliCommand::Help(topic) => {
            print!("{}", super::help_text(topic));
            exit::OK
        }
        CliCommand::Version => {
            println!("locknote-cli {} (protocol {})", env!("CARGO_PKG_VERSION"), protocol::PROTOCOL);
            exit::OK
        }
        CliCommand::VaultAdd(add) => vault_add(add, swap_lock_name),
    }
}

fn fail(code: i32, message: &str) -> i32 {
    eprintln!("{}", message);
    code
}

fn default_exe() -> io::Result<PathBuf> {
    let me = std::env::current_exe()?;
    Ok(me.with_file_name("LockNote.exe"))
}

/// Standard input, at most `MAX_VALUE_BYTES` plus a line break and one byte
/// (to tell a value over the cap), wiped on drop.
fn read_stdin() -> Result<Zeroizing<Vec<u8>>, String> {
    // Reserved at once: a buffer that grows leaves copies behind.
    let mut buf = Zeroizing::new(Vec::with_capacity(super::MAX_VALUE_BYTES + 3));
    io::stdin()
        .lock()
        .take(super::MAX_VALUE_BYTES as u64 + 3)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn vault_add(add: AddArgs, swap_lock_name: &dyn Fn(&Path) -> String) -> i32 {
    // Everything the client can check is checked before LockNote is asked:
    // no password is typed for a request that would be refused anyway.
    // Absolute: the same file is checked, identified and started (a bare
    // name would be looked up on the PATH by `Command`).
    let exe = match add.exe.as_deref().map(|p| std::path::absolute(p)).unwrap_or_else(default_exe) {
        Ok(p) => p,
        Err(e) => return fail(exit::FAILED, &get("cli.client.io").replace("{reason}", &e.to_string())),
    };
    if !exe.is_file() {
        return fail(exit::USAGE, &get("cli.client.exe_missing").replace("{path}", &exe.display().to_string()));
    }
    let name = match super::check_name(&add.name) {
        Ok(n) => n,
        Err(e) => return fail(exit::REFUSED, &e.message()),
    };
    let Some(category) = super::check_category(&add.category) else {
        // Not echoed: it may hold control characters.
        return fail(exit::REFUSED, &get("cli.refused.unknown_category").replace("{category}", "?"));
    };
    let value = match add.source {
        Source::Generate => Zeroizing::new(String::new()),
        Source::Stdin => {
            if win::stdin_is_console() {
                return fail(exit::REFUSED, &ValueError::Console.message());
            }
            let raw = match read_stdin() {
                Ok(b) => b,
                Err(e) => return fail(exit::FAILED, &get("cli.client.stdin_read").replace("{reason}", &e)),
            };
            match super::value_from_stdin(raw) {
                Ok(v) => v,
                Err(e) => return fail(exit::REFUSED, &e.message()),
            }
        }
    };
    let request = Request { name, category, source: add.source, client: env!("CARGO_PKG_VERSION").to_string(), value };
    let Some(bytes) = protocol::encode_request(&request) else {
        return fail(exit::REFUSED, &get("cli.refused.unknown_category").replace("{category}", &request.category));
    };
    drop(request);

    let identity = match win::file_identity(&exe) {
        Ok(id) => id,
        Err(e) => {
            return fail(
                exit::FAILED,
                &get("cli.client.identity").replace("{path}", &exe.display().to_string()).replace("{reason}", &e.to_string()),
            )
        }
    };
    let pipe = win::pipe_name(&identity);
    let lock = swap_lock_name(&exe);

    let mut started: Option<std::process::Child> = None;
    let mut said_waiting = false;
    let mut deadline = Instant::now() + SERVER_WAIT;
    let client = loop {
        let (found, state) = match PipeClient::connect(&pipe, Duration::from_secs(1)) {
            Ok(Connect::Open(c)) => (Some(c), PipeState::Open),
            Ok(Connect::Missing) => (None, PipeState::Missing),
            Ok(Connect::Busy) => (None, PipeState::Busy),
            Err(e) => return fail(exit::FAILED, &get("cli.client.io").replace("{reason}", &e.to_string())),
        };
        let swap = state == PipeState::Missing && win::mutex_exists(&lock);
        let instance = state == PipeState::Missing && !swap && win::mutex_exists(win::INSTANCE_MUTEX);
        match (route(state, swap, instance), started.as_mut()) {
            (Route::Send, _) => break found.expect("route Send has a pipe"),
            // A server this client started: wait for its pipe whatever the
            // mutexes say (it takes them before creating the pipe).
            (_, Some(child)) => {
                if let Ok(Some(status)) = child.try_wait() {
                    return fail(exit::FAILED, &get("cli.client.exited").replace("{code}", &code_of(status)));
                }
            }
            (Route::Wait, None) => {
                if !said_waiting {
                    eprintln!("{}", get("cli.client.waiting").replace("{secs}", &SERVER_WAIT.as_secs().to_string()));
                    said_waiting = true;
                }
            }
            (Route::OtherCopy, None) => return fail(exit::UNAVAILABLE, get("cli.client.other_copy")),
            (Route::Start, None) => {
                // No console handles: LockNote's own log lines (and those of
                // the swap helper it starts at exit) never reach the caller.
                let spawned = std::process::Command::new(&exe)
                    .arg(super::COMMAND_SERVER_ARG)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                match spawned {
                    Ok(child) => {
                        win::allow_foreground(child.id());
                        started = Some(child);
                        // Its own time to start, whatever was waited before.
                        deadline = Instant::now() + SERVER_WAIT;
                    }
                    Err(e) => return fail(exit::FAILED, &get("cli.client.start_failed").replace("{reason}", &e.to_string())),
                }
                continue;
            }
        }
        if Instant::now() >= deadline {
            return fail(exit::UNAVAILABLE, get("cli.client.wait_timeout"));
        }
        std::thread::sleep(POLL);
    };

    // The server must be this exe: never send a request, its value
    // included, to a pipe another program created under the name.
    let server_ok = client
        .server_pid()
        .and_then(|pid| {
            let image = win::process_image(pid)?;
            Ok((pid, win::file_identity(&image)? == identity))
        });
    let pid = match server_ok {
        Ok((pid, true)) => pid,
        Ok((_, false)) | Err(_) => return fail(exit::FAILED, get("cli.client.not_ours")),
    };
    win::allow_foreground(pid);
    if let Err(e) = client.write_message(&bytes) {
        return fail(exit::FAILED, &get("cli.client.io").replace("{reason}", &e.to_string()));
    }
    drop(bytes);
    let answer = match client.read_message(protocol::MAX_ANSWER_BYTES) {
        Ok(raw) => protocol::decode_answer(&raw),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
            let code = started.as_mut().and_then(|c| c.wait().ok()).map_or_else(|| "?".to_string(), code_of);
            return fail(exit::FAILED, &get("cli.client.exited").replace("{code}", &code));
        }
        Err(e) => return fail(exit::FAILED, &get("cli.client.io").replace("{reason}", &e.to_string())),
    };
    // Closed before anything is printed: the server waits for it to end
    // the connection (`PipeServer::end`).
    drop(client);
    match answer {
        Ok(a) => report(&a),
        Err(e) => fail(exit::FAILED, &get("cli.client.io").replace("{reason}", &e.to_string())),
    }
}

fn code_of(status: std::process::ExitStatus) -> String {
    status.code().map_or_else(|| "?".to_string(), |c| c.to_string())
}

/// Print the answer's message (stdout for `ok`, stderr otherwise) and
/// return its exit code.
pub fn report(answer: &Answer) -> i32 {
    if answer.status == Status::Ok {
        println!("{}", answer.message);
        let _ = io::stdout().flush();
    } else {
        eprintln!("{}", answer.message);
    }
    answer.status.exit_code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_chosen_in_the_order_of_the_spec() {
        use PipeState::*;
        for swap in [false, true] {
            for instance in [false, true] {
                assert_eq!(route(Open, swap, instance), Route::Send, "a pipe that answers wins");
                assert_eq!(route(Busy, swap, instance), Route::Wait, "a pipe serving another command is waited for");
            }
        }
        assert_eq!(route(Missing, true, true), Route::Wait);
        assert_eq!(route(Missing, true, false), Route::Wait);
        assert_eq!(route(Missing, false, true), Route::OtherCopy);
        assert_eq!(route(Missing, false, false), Route::Start);
    }

    #[test]
    fn the_wait_is_the_swap_lock_wait() {
        assert_eq!(SERVER_WAIT, crate::storage::swap_common::SWAP_LOCK_WAIT);
    }
}
