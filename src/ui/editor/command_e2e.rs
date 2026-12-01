// End-to-end tests of locknote-cli in an open session (docs/SPEC.md §10f,
// "Tests"): the real `locknote-cli.exe` is started as a separate process
// against the real session server of this test process, through the real
// pipe and protocol, down to `command_flow::run_command`. Only the window's
// steps are a fake (a scripted user and an in-memory vault), on the real
// rules (`vault_add::check_new` on `categories::effective`, the UI's
// comparison), the note's generator options and the window's program label.
//
// LockNote.exe is never started: every `vault add` names an `--exe` (this
// test binary, so the client's check of the server's image holds for this
// process). The cases that need the real windows (the question, the
// password dialog, 2FA) or the command mode (`--command-server`) are not
// here: see §10f "Tests".
//
// The CLI is the one `cargo test` builds (`target/<profile>/locknote-cli.exe`);
// `cargo test --bin locknote` does not build it: a missing or older one fails
// the test, run `cargo build --bin locknote-cli` first then.
//
// Exit codes, the value cap and the name cap are the numbers of the spec,
// not the product's constants: a change of either side fails here.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use super::command_flow::{run_command, CommandSteps};
use crate::features::cli::protocol::{Answer, Request, Status};
use crate::features::vault::SecretEntry;
use crate::settings::Settings;
use crate::ui::command_server::{self, answer, WM_COMMAND_REQUEST};
use zeroize::Zeroizing;

/// §10f "Exit codes".
const OK: i32 = 0;
const USAGE: i32 = 2;
const REFUSED: i32 = 3;
const CANCELLED: i32 = 4;
const UNAVAILABLE: i32 = 5;
const FAILED: i32 = 6;

/// §10f "Commands": 1 MiB of value, 200 characters of name.
const VALUE_CAP: usize = 1_048_576;
const NAME_CAP: usize = 200;

/// Longest run of one CLI process. A case answers in well under a second,
/// but the start of a process can stall for seconds on this machine (the
/// antivirus checks the children of a freshly built binary); above the
/// client's own wait for a server (`SERVER_WAIT`, 60 s) too. Past it the
/// child is killed and the test fails.
const CHILD_LIMIT: Duration = Duration::from_secs(180);

/// The same time-out as the product's: a limit below it would kill a
/// client that waits as it should.
#[test]
fn e2e_the_child_limit_is_above_the_clients_own_wait() {
    assert!(CHILD_LIMIT > crate::features::cli::client::SERVER_WAIT * 2);
}

// ---------------------------------------------------------------------------
// The CLI binary
// ---------------------------------------------------------------------------

/// `target/<profile>/locknote-cli.exe`: the nearest folder above the test
/// binary that holds it (the test binary sits in `deps/` or, with newer
/// Cargo, in `build/locknote/<hash>/`). Missing or older than its sources:
/// the test fails (never a stale binary tested in silence).
fn cli_exe() -> PathBuf {
    let me = std::env::current_exe().expect("test binary path");
    let cli = me
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("locknote-cli.exe"))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("no locknote-cli.exe above {}: run `cargo test` (it builds every binary) or `cargo build --bin locknote-cli`", me.display()));
    let built = std::fs::metadata(&cli).and_then(|m| m.modified()).unwrap_or_else(|e| panic!("{}: {e}", cli.display()));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = vec![
        root.join("src/bin/locknote_cli.rs"),
        root.join("src/features/i18n/mod.rs"),
        root.join("src/storage/swap_common.rs"),
    ];
    for entry in std::fs::read_dir(root.join("src/features/cli")).expect("src/features/cli") {
        sources.push(entry.expect("entry").path());
    }
    for src in sources {
        let changed = std::fs::metadata(&src).and_then(|m| m.modified()).unwrap_or_else(|e| panic!("{}: {e}", src.display()));
        assert!(
            changed <= built,
            "{} is older than {}: run `cargo test` (it builds every binary) or `cargo build --bin locknote-cli`",
            cli.display(),
            src.display()
        );
    }
    cli
}

/// A folder of the OS temp dir, removed when dropped (also when the test
/// fails).
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static N: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "locknote-cli-e2e-{tag}-{}-{}-{nanos}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).expect("scratch");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
    pid: u32,
}

impl Run {
    fn output(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Run the CLI with `args` and `stdin` (None: no input), LOCALAPPDATA and
/// TEMP pointed at a scratch folder. Killed past `CHILD_LIMIT`, the input
/// written meanwhile from another thread (a stalled child cannot block it).
fn cli(args: &[&str], stdin: Option<&[u8]>) -> Run {
    // Never the default exe (`target/<profile>/locknote.exe`, a real
    // LockNote the client would start in command mode).
    assert!(!args.contains(&"add") || args.contains(&"--exe"), "every vault add names its --exe: {args:?}");
    let scratch = Scratch::new("env");
    let mut child = Command::new(cli_exe())
        .args(args)
        .env("LOCALAPPDATA", &scratch.0)
        .env("TEMP", &scratch.0)
        .env("TMP", &scratch.0)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start locknote-cli");
    let pid = child.id();
    let writer = stdin.map(|bytes| {
        let mut input = child.stdin.take().expect("stdin");
        let bytes = bytes.to_vec();
        // The CLI may refuse before reading everything (broken pipe): its
        // exit code is what the test looks at.
        std::thread::spawn(move || {
            let _ = input.write_all(&bytes);
        })
    });
    let started = Instant::now();
    while child.try_wait().expect("wait").is_none() {
        if started.elapsed() > CHILD_LIMIT {
            let _ = child.kill();
            panic!("locknote-cli {:?} still running after {:?}", args, CHILD_LIMIT);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(w) = writer {
        w.join().expect("stdin writer");
    }
    let out = child.wait_with_output().expect("output");
    Run {
        code: out.status.code().expect("exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        pid,
    }
}

fn this_exe() -> String {
    std::env::current_exe().expect("test binary path").display().to_string()
}

/// `vault add --name <name> --category <category> <source> --exe <this>`.
fn add(name: &str, category: &str, source: &str, stdin: Option<&[u8]>) -> Run {
    let exe = this_exe();
    cli(&["vault", "add", "--name", name, "--category", category, source, "--exe", &exe], stdin)
}

/// `run` ended with `code`. A success prints its message on stdout and
/// nothing on stderr; a failure prints on stderr only (§10f "Commands").
fn assert_code(run: &Run, code: i32) {
    assert_eq!(run.code, code, "exit code; output:\n{}", run.output());
    if code == OK {
        assert!(run.stderr.is_empty(), "nothing on stderr for a success: {}", run.stderr);
    } else {
        assert!(run.stdout.is_empty(), "nothing on stdout for a failure: {}", run.stdout);
        assert!(!run.stderr.trim().is_empty(), "a failure says why on stderr");
    }
}

// ---------------------------------------------------------------------------
// The session: a scripted user and an in-memory vault
// ---------------------------------------------------------------------------

/// What the user does and what the vault holds; what the session saw.
struct Script {
    /// The note's settings: its categories and its generator options.
    settings: Settings,
    secrets: Vec<SecretEntry>,
    locked: bool,
    busy: bool,
    /// The answer to the question.
    yes: bool,
    /// The note is locked while the question is shown.
    lock_during_question: bool,
    /// A secret (name, category) added by the user while the question is
    /// shown.
    added_during_question: Option<(String, String)>,
    save_fails: bool,
    /// What the question showed: name, category, program.
    asked: Vec<(String, String, String)>,
    /// The note was marked modified (by an add).
    modified: bool,
    saves: usize,
}

/// The date `add` gives a new secret (the window's clock).
const FAKE_NOW: u64 = 1_800_000_000;

impl Default for Script {
    fn default() -> Self {
        let mut settings = Settings::default();
        settings.vault_categories = vec!["General".into(), "Cloud".into(), "Équipe".into()];
        Script {
            settings,
            secrets: vec![SecretEntry::in_category("gmail", "pw1", "General")],
            locked: false,
            busy: false,
            yes: true,
            lock_during_question: false,
            added_during_question: None,
            save_fails: false,
            asked: Vec::new(),
            modified: false,
            saves: 0,
        }
    }
}

impl Script {
    fn secret(&self, name: &str) -> Option<&SecretEntry> {
        self.secrets.iter().find(|s| s.name == name)
    }
}

/// The window's steps (`command_ops::FormCommandSteps`) on a `Script`.
struct Steps<'a> {
    script: &'a mut Script,
    client_pid: Option<u32>,
}

impl CommandSteps for Steps<'_> {
    fn unavailable(&self) -> Option<Answer> {
        if self.script.locked {
            return Some(answer(Status::Locked, crate::features::i18n::get("cli.answer.locked")));
        }
        if self.script.busy {
            return Some(answer(Status::Busy, crate::features::i18n::get("cli.answer.busy")));
        }
        None
    }

    fn check(&self, request: &Request) -> Result<(String, String), Answer> {
        // As `EditorForm::vault_categories`: the effective list.
        crate::features::vault_add::check_new(
            &self.script.secrets,
            &crate::features::vault::categories::effective(&self.script.settings.vault_categories),
            &request.name,
            &request.category,
            &crate::ui::vault_panel::same_category_name,
        )
        .map_err(|r| answer(r.status(), r.message(request.name.trim(), request.category.trim())))
    }

    fn program(&self) -> String {
        super::command_ops::program_label(self.client_pid)
    }

    fn confirm(&mut self, name: &str, category: &str, program: &str) -> bool {
        self.script.asked.push((name.into(), category.into(), program.into()));
        if self.script.lock_during_question {
            self.script.locked = true;
        }
        if let Some((n, c)) = self.script.added_during_question.take() {
            self.script.secrets.push(SecretEntry::in_category(&n, "typed meanwhile", &c));
        }
        self.script.yes
    }

    fn generate(&self, name: &str, category: &str) -> Result<Zeroizing<String>, Answer> {
        crate::features::vault_add::generate_value(&self.script.settings).map_err(|r| answer(r.status(), r.message(name, category)))
    }

    fn add(&mut self, name: &str, category: &str, value: &str) {
        self.script.secrets.push(SecretEntry::in_category(name, value, category).with_history(None, Some(FAKE_NOW)));
        self.script.modified = true;
    }

    fn save(&mut self) -> Result<(), String> {
        if self.script.save_fails {
            return Err("disk full".into());
        }
        self.script.saves += 1;
        self.script.modified = false;
        Ok(())
    }
}

/// One session server at a time: the inbox is process-wide and the pipe
/// name is this binary's.
static SESSION_LOCK: Mutex<()> = Mutex::new(());

/// The script of the running session, read by the window procedure.
static SCRIPT: Mutex<Option<Arc<Mutex<Script>>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The answer of the session to `incoming`: the sequence on the script. A
/// panic of the fake is an answer the test sees (a panic out of the window
/// procedure would abort the whole test binary).
fn handle(incoming: &command_server::Incoming) -> Answer {
    let Some(script) = lock(&SCRIPT).clone() else {
        return answer(Status::Failed, "test: no script for the session");
    };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut script = lock(&script);
        run_command(&mut Steps { script: &mut script, client_pid: incoming.client_pid }, &incoming.request)
    }));
    ran.unwrap_or_else(|_| answer(Status::Failed, "test: the fake panicked"))
}

unsafe extern "system" fn session_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, PostQuitMessage, WM_DESTROY};
    match msg {
        // As `events.rs` (pinned by `e2e_the_window_wiring_is_the_one_tested_here`):
        // take the request, run the sequence, reply.
        WM_COMMAND_REQUEST => {
            if let Some(incoming) = command_server::take_incoming() {
                let a = handle(&incoming);
                incoming.reply(a);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// An open session of this test binary: a message-only window on its own
/// thread with the real session server, as `editor/mod.rs` runs them.
struct Session {
    script: Arc<Mutex<Script>>,
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
    _lock: MutexGuard<'static, ()>,
}

impl Session {
    fn open(script: Script) -> Session {
        let guard = lock(&SESSION_LOCK);
        let script = Arc::new(Mutex::new(script));
        *lock(&SCRIPT) = Some(script.clone());
        let exe = std::env::current_exe().expect("test binary path");
        let (tx, rx) = std::sync::mpsc::channel::<Result<isize, String>>();
        let thread = std::thread::spawn(move || {
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, GetMessageW, RegisterClassW, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
                WNDCLASSW,
            };
            let class_name = windows::core::w!("LockNoteCliE2eSession");
            let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.expect("module");
            let wc = WNDCLASSW { lpfnWndProc: Some(session_wnd_proc), hInstance: instance.into(), lpszClassName: class_name, ..Default::default() };
            // Registered by the first session; later ones reuse the class.
            let _ = unsafe { RegisterClassW(&wc) };
            let hwnd = match unsafe {
                CreateWindowExW(WINDOW_EX_STYLE(0), class_name, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None)
            } {
                Ok(h) => h,
                Err(e) => {
                    let _ = tx.send(Err(format!("window: {e}")));
                    return;
                }
            };
            let Some(server) = command_server::start_session_server(&exe, hwnd.0 as isize) else {
                let _ = tx.send(Err("session server not started (see stderr)".into()));
                return;
            };
            let _ = tx.send(Ok(hwnd.0 as isize));
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                unsafe { DispatchMessageW(&msg) };
            }
            // As the editor: the server goes once the message loop ended.
            drop(server);
        });
        let hwnd = rx.recv().expect("session thread").unwrap_or_else(|e| panic!("{e}"));
        Session { script, hwnd, thread: Some(thread), _lock: guard }
    }

    fn script(&self) -> MutexGuard<'_, Script> {
        lock(&self.script)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let hwnd = windows::Win32::Foundation::HWND(self.hwnd as *mut _);
        unsafe { PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default()) }.expect("close the session window");
        if let Some(t) = self.thread.take() {
            let ended = t.join();
            if ended.is_err() && !std::thread::panicking() {
                panic!("session thread panicked");
            }
        }
        *lock(&SCRIPT) = None;
    }
}

// ---------------------------------------------------------------------------
// The wiring of the real window
// ---------------------------------------------------------------------------

/// The window procedure above stands for `events.rs`, and the session above
/// for `editor/mod.rs`: both are pinned to the same calls in the same order.
#[test]
fn e2e_the_window_wiring_is_the_one_tested_here() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let events = crate::read_source(root.join("src/ui/editor/events.rs"));
    let at = events.find("if msg == crate::ui::command_server::WM_COMMAND_REQUEST {").expect("events.rs handles WM_COMMAND_REQUEST");
    let block = &events[at..];
    let take = block.find("crate::ui::command_server::take_incoming()").expect("takes the request");
    let run = block.find("f2.on_command_request(&incoming.request, incoming.client_pid)").expect("runs the sequence");
    let reply = block.find("incoming.reply(a);").expect("replies");
    let ret = block.find("return Some(0);").expect("handled");
    assert!(take < run && run < reply && reply < ret, "take, run, reply, in that order");
    let ops = crate::read_source(root.join("src/ui/editor/command_ops.rs"));
    assert!(ops.contains("super::command_flow::run_command(&mut FormCommandSteps { form: self, client_pid }, request)"), "on_command_request runs run_command");
    assert!(ops.contains("program_label(self.client_pid)"), "the window's program label is the one tested");

    let editor = crate::read_source(root.join("src/ui/editor/mod.rs"));
    let start = editor.find("crate::ui::command_server::start_session_server(&form.exe_path, h as isize)").expect("the session starts the server");
    let dispatch = editor.find("nwg::dispatch_thread_events();").expect("message loop");
    let stop = editor.find("drop(command_server);").expect("server stopped");
    assert!(start < dispatch && dispatch < stop, "server started before the message loop, stopped after it");
}

// ---------------------------------------------------------------------------
// Help and usage (no session needed)
// ---------------------------------------------------------------------------

#[test]
fn e2e_help_is_printed_with_code_0() {
    for arg in ["/?", "-?", "-h", "--help", "help"] {
        let run = cli(&[arg], None);
        assert_code(&run, OK);
        assert!(run.stdout.contains("vault add") && run.stdout.contains("--generate") && run.stdout.contains("--stdin"), "{arg}: {}", run.stdout);
    }
    let run = cli(&["--version"], None);
    assert_code(&run, OK);
    assert!(run.stdout.contains(env!("CARGO_PKG_VERSION")), "{}", run.stdout);
}

#[test]
fn e2e_usage_errors_end_with_code_2() {
    let exe = this_exe();
    for args in [
        vec!["vault", "add", "--name", "x", "--category", "General", "--exe", exe.as_str()],
        vec!["vault", "add", "--name", "x", "--category", "General", "--generate", "--stdin", "--exe", exe.as_str()],
        vec!["vault", "add", "--name", "x", "--category", "General", "--value", "s3cret", "--exe", exe.as_str()],
        vec!["vault", "remove", "--name", "x"],
        vec!["--nope"],
    ] {
        let run = cli(&args, None);
        assert_code(&run, USAGE);
        assert!(!run.output().contains("s3cret"), "a value given as an argument is never echoed: {}", run.output());
    }
}

#[test]
fn e2e_an_exe_that_does_not_exist_is_a_usage_error() {
    let scratch = Scratch::new("missing");
    let missing = scratch.0.join("LockNote.exe").display().to_string();
    let run = cli(&["vault", "add", "--name", "x", "--category", "General", "--generate", "--exe", &missing], None);
    assert_code(&run, USAGE);
}

// ---------------------------------------------------------------------------
// Application open
// ---------------------------------------------------------------------------

#[test]
fn e2e_a_generated_secret_is_added_saved_and_never_shown() {
    let session = Session::open(Script::default());
    let run = add("vm_test1", "general", "--generate", None);
    assert_code(&run, OK);
    let s = session.script();
    // The question named the secret as the note spells its category, and
    // the calling program as the window shows it: the client's PID came
    // through the pipe.
    assert_eq!(s.asked.len(), 1);
    assert_eq!((s.asked[0].0.as_str(), s.asked[0].1.as_str()), ("vm_test1", "General"));
    assert_eq!(s.asked[0].2, format!("locknote-cli.exe (PID {})", run.pid));
    assert_eq!(s.saves, 1, "saved at once");
    assert!(!s.modified, "nothing left to save");
    let secret = s.secret("vm_test1").expect("added");
    assert_eq!((secret.category.as_str(), secret.modified), ("General", Some(FAKE_NOW)));
    assert!(secret.value.len() >= 8, "a generated value");
    assert!(!run.output().contains(secret.value.as_str()), "the generated value is never shown: {}", run.output());
    assert!(run.stdout.contains("vm_test1"), "the answer (stdout) names the secret: {}", run.output());
}

#[test]
fn e2e_the_generator_uses_the_notes_options_and_its_refusal_is_code_6() {
    let mut script = Script::default();
    script.settings.passgen.length = 40;
    (script.settings.passgen.upper, script.settings.passgen.lower, script.settings.passgen.symbols) = (false, false, false);
    let session = Session::open(script);
    let run = add("vm_digits", "General", "--generate", None);
    assert_code(&run, OK);
    let value = session.script().secret("vm_digits").expect("added").value.clone();
    assert!(value.len() == 40 && value.bytes().all(|b| b.is_ascii_digit()), "40 digits: {value}");
    drop(session);

    let mut script = Script::default();
    script.settings.passgen.digits = false;
    (script.settings.passgen.upper, script.settings.passgen.lower, script.settings.passgen.symbols) = (false, false, false);
    let session = Session::open(script);
    let run = add("vm_nothing", "General", "--generate", None);
    assert_code(&run, FAILED);
    let s = session.script();
    assert!(s.secret("vm_nothing").is_none() && s.saves == 0);
}

#[test]
fn e2e_a_value_from_stdin_is_stored_exactly_without_one_trailing_line_break() {
    let session = Session::open(Script::default());
    for (name, input, stored) in [
        ("vm_lf", &b"MonMotDePasse\n"[..], "MonMotDePasse"),
        ("vm_crlf", b"MonMotDePasse\r\n", "MonMotDePasse"),
        ("vm_none", b"p@ss w0rd \xc3\xa9", "p@ss w0rd é"),
        ("vm_inner", b"line1\nline2\n", "line1\nline2"),
        ("vm_two_breaks", b"x\n\n", "x\n"),
        ("vm_cr", b"x\r", "x\r"),
    ] {
        let run = add(name, "General", "--stdin", Some(input));
        assert_code(&run, OK);
        let s = session.script();
        assert_eq!(s.secret(name).expect("added").value, stored, "{name}");
        assert!(!run.output().contains(stored), "{name}: the value is never shown: {}", run.output());
    }
}

#[test]
fn e2e_a_value_of_1_mib_is_taken_and_one_byte_more_is_refused() {
    let session = Session::open(Script::default());
    let run = add("vm_big", "General", "--stdin", Some(&vec![b'a'; VALUE_CAP]));
    assert_code(&run, OK);
    assert_eq!(session.script().secret("vm_big").expect("added").value.len(), VALUE_CAP);
    let run = add("vm_too_big", "General", "--stdin", Some(&vec![b'a'; VALUE_CAP + 1]));
    assert_code(&run, REFUSED);
    let s = session.script();
    assert!(s.secret("vm_too_big").is_none());
    assert_eq!(s.asked.len(), 1, "refused before any question");
}

#[test]
fn e2e_bad_values_are_refused_before_the_question() {
    let session = Session::open(Script::default());
    for (name, input) in [("vm_empty", &b""[..]), ("vm_only_break", b"\n"), ("vm_nul", b"a\0b"), ("vm_latin1", b"caf\xe9")] {
        let run = add(name, "General", "--stdin", Some(input));
        assert_code(&run, REFUSED);
    }
    let s = session.script();
    assert!(s.asked.is_empty() && s.saves == 0, "nothing asked, nothing saved");
    assert_eq!(s.secrets.len(), 1);
}

#[test]
fn e2e_a_duplicate_is_refused_ignoring_case_without_a_question() {
    let session = Session::open(Script::default());
    for name in ["gmail", "GMAIL", "  Gmail "] {
        let run = add(name, "General", "--generate", None);
        assert_code(&run, REFUSED);
    }
    // The same name in another category is another secret.
    let run = add("gmail", "Cloud", "--generate", None);
    assert_code(&run, OK);
    let s = session.script();
    assert_eq!(s.asked.len(), 1, "only the accepted one was asked");
    assert_eq!(s.secrets.iter().filter(|e| e.name.eq_ignore_ascii_case("gmail")).count(), 2);
}

#[test]
fn e2e_a_duplicate_typed_during_the_question_wins_over_yes() {
    let session = Session::open(Script { added_during_question: Some(("VM_RACE".into(), "General".into())), ..Default::default() });
    let run = add("vm_race", "General", "--generate", None);
    assert_code(&run, REFUSED);
    let s = session.script();
    assert_eq!(s.asked.len(), 1);
    assert_eq!(s.secrets.iter().filter(|e| e.name.eq_ignore_ascii_case("vm_race")).count(), 1, "only the one typed in the window");
    assert_eq!(s.saves, 0);
}

#[test]
fn e2e_categories_are_matched_ignoring_case_and_accents_and_must_exist() {
    let session = Session::open(Script::default());
    let run = add("vm_team", "equipe", "--generate", None);
    assert_code(&run, OK);
    assert_eq!(session.script().secret("vm_team").expect("added").category, "Équipe", "the note's spelling");
    let run = add("vm_nowhere", "Inexistante", "--generate", None);
    assert_code(&run, REFUSED);
    let s = session.script();
    assert!(s.secret("vm_nowhere").is_none());
    assert_eq!(s.asked.len(), 1);
}

#[test]
fn e2e_bad_names_are_refused() {
    let session = Session::open(Script::default());
    let long = "x".repeat(NAME_CAP + 1);
    for name in ["a]b", "", "   ", "line\nbreak", "zero\u{200B}width", long.as_str()] {
        let run = add(name, "General", "--generate", None);
        assert_code(&run, REFUSED);
    }
    // 200 characters is still a name.
    let run = add(&"y".repeat(NAME_CAP), "General", "--generate", None);
    assert_code(&run, OK);
    let s = session.script();
    assert_eq!((s.asked.len(), s.saves, s.secrets.len()), (1, 1, 2));
}

#[test]
fn e2e_no_to_the_question_adds_nothing() {
    let session = Session::open(Script { yes: false, ..Default::default() });
    let run = add("vm_no", "General", "--generate", None);
    assert_code(&run, CANCELLED);
    let s = session.script();
    assert_eq!(s.asked.len(), 1);
    assert!(s.secret("vm_no").is_none() && s.saves == 0);
}

#[test]
fn e2e_a_locked_or_busy_session_refuses_with_code_5() {
    for script in [Script { locked: true, ..Default::default() }, Script { busy: true, ..Default::default() }] {
        let session = Session::open(script);
        let run = add("vm_later", "General", "--generate", None);
        assert_code(&run, UNAVAILABLE);
        let s = session.script();
        assert!(s.asked.is_empty() && s.secret("vm_later").is_none() && s.saves == 0);
    }
}

#[test]
fn e2e_a_lock_during_the_question_wins_over_yes() {
    let session = Session::open(Script { lock_during_question: true, ..Default::default() });
    let run = add("vm_locked", "General", "--generate", None);
    assert_code(&run, UNAVAILABLE);
    let s = session.script();
    assert_eq!(s.asked.len(), 1);
    assert!(s.secret("vm_locked").is_none() && s.saves == 0);
}

#[test]
fn e2e_a_failed_save_ends_with_code_6() {
    let session = Session::open(Script { save_fails: true, ..Default::default() });
    let run = add("vm_unsaved", "General", "--generate", None);
    assert_code(&run, FAILED);
    assert!(run.stderr.contains("disk full"), "the reason is told: {}", run.output());
    // As Add: the secret is in the window, the note marked modified, for
    // the user to save (§10f "Application open").
    let s = session.script();
    assert!(s.secret("vm_unsaved").is_some() && s.modified && s.saves == 0);
}

#[test]
fn e2e_requests_one_after_the_other_are_all_served() {
    let session = Session::open(Script::default());
    for i in 0..5 {
        let run = add(&format!("vm_seq_{i}"), "General", "--generate", None);
        assert_code(&run, OK);
    }
    let s = session.script();
    assert_eq!((s.asked.len(), s.saves), (5, 5));
    assert!((0..5).all(|i| s.secret(&format!("vm_seq_{i}")).is_some()));
}

// ---------------------------------------------------------------------------
// Squatting
// ---------------------------------------------------------------------------

/// A pipe with the name of an exe, created by a process that is not that
/// exe (here: this test binary, for a data file given as `--exe`), is
/// refused by the client before anything is sent. A data file, not a copy
/// of an exe: the antivirus scan of a fresh exe delays the client by
/// seconds.
#[test]
fn e2e_a_pipe_held_by_another_program_gets_nothing() {
    use crate::features::cli::win::{self, PipeServer, Wait};
    let scratch = Scratch::new("squat");
    let target = scratch.0.join("not-locknote.dat");
    std::fs::write(&target, b"not LockNote").expect("target");
    let server = PipeServer::create(&win::pipe_name(&win::file_identity(&target).expect("identity"))).expect("squatting pipe");
    // The pipe's handles stay on one thread: the reader owns the server.
    let reader = std::thread::spawn(move || match server.accept(Some(CHILD_LIMIT)) {
        Ok(Wait::Done(())) => match server.read_message(crate::features::cli::protocol::MAX_REQUEST_BYTES, CHILD_LIMIT) {
            Ok(Wait::Done(bytes)) => bytes.len(),
            _ => 0,
        },
        _ => 0,
    });
    let run = cli(&["vault", "add", "--name", "x", "--category", "General", "--stdin", "--exe", &target.display().to_string()], Some(b"SQUAT-SECRET\n"));
    assert_code(&run, FAILED);
    assert!(!run.output().contains("SQUAT-SECRET"));
    let got = reader.join().expect("reader");
    assert_eq!(got, 0, "the squatting pipe received {got} bytes");
}
