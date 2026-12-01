// The command channel inside LockNote.exe (docs/SPEC.md §10f): the server
// of an open session (requests handed to the UI thread, which asks and
// saves) and the command mode (`LockNote.exe --command-server`, started by
// locknote-cli when no LockNote is open: one request, then exit).
//
// The pipe thread never touches the window state: it posts
// `WM_COMMAND_REQUEST` and waits for the UI thread's answer. Logs carry the
// status and the client's PID, never a name, a category or a value.

use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use crate::features::cli::protocol::{self, Answer, Request, Status};
use crate::features::cli::win::{self, End, PipeServer, StopHandle, Wait};
use crate::features::cli::Source;
use crate::features::i18n::get;
use zeroize::Zeroizing;

/// Posted to the main window when a request waits in `INBOX` (WM_APP+8).
pub const WM_COMMAND_REQUEST: u32 = 0x8008;

/// Longest wait for a request once a client is connected.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the answer to leave.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait, once the answer is sent, for the client to read it and
/// close its end (`PipeServer::end`).
const END_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait of the command mode for its client.
const COMMAND_ACCEPT_TIMEOUT: Duration = Duration::from_secs(30);

fn log(line: &str) {
    eprintln!("{}", line);
    crate::storage::log_cli_event(line);
}

pub(crate) fn answer(status: Status, message: impl Into<String>) -> Answer {
    Answer { status, message: message.into() }
}

pub(crate) fn failed(reason: &str) -> Answer {
    answer(Status::Failed, get("cli.answer.failed").replace("{reason}", reason))
}

/// Read one request from the connected client: decoded, its value checked
/// (`check_value_bytes`) and moved into the request. `Err`: the answer to
/// send back (protocol error, bad value), or `None` when nothing came.
fn receive(server: &PipeServer) -> Result<Request, Option<Answer>> {
    let raw = match server.read_message(protocol::MAX_REQUEST_BYTES, READ_TIMEOUT) {
        Ok(Wait::Done(raw)) => raw,
        Ok(w) => {
            log(&format!("WARN cli: refused reason=no_request wait={:?}", w));
            return Err(None);
        }
        Err(e) => {
            log(&format!("WARN cli: refused reason=read err={}", e));
            return Err(Some(answer(Status::Protocol, get("cli.answer.protocol").replace("{reason}", "read"))));
        }
    };
    let (mut request, body) = match protocol::decode_request(&raw) {
        Ok(r) => r,
        Err(e) => {
            log(&format!("WARN cli: refused reason=protocol err={}", e));
            return Err(Some(answer(Status::Protocol, get("cli.answer.protocol").replace("{reason}", &e.to_string()))));
        }
    };
    if request.source == Source::Stdin {
        match crate::features::cli::check_value_bytes(body) {
            Ok(v) => request.value = v,
            Err(e) => {
                log(&format!("WARN cli: refused reason=invalid_value kind={:?}", e));
                return Err(Some(answer(Status::InvalidValue, e.message())));
            }
        }
    }
    Ok(request)
}

/// Send the answer, then end the connection once the client has read it
/// (an answer not sent ends it at once).
fn send_and_end(server: &PipeServer, a: &Answer, started: Instant) {
    match server.write_message(&protocol::encode_answer(a), WRITE_TIMEOUT) {
        Ok(Wait::Done(())) => log(&format!("INFO cli: answered status={} ms={}", a.status.as_str(), started.elapsed().as_millis())),
        Ok(_) => {
            log(&format!("WARN cli: answer not sent status={} reason=timeout", a.status.as_str()));
            server.disconnect();
            return;
        }
        Err(e) => {
            log(&format!("WARN cli: answer not sent status={} err={}", a.status.as_str(), e));
            server.disconnect();
            return;
        }
    }
    match server.end(END_TIMEOUT) {
        End::ClientClosed => {}
        // The session ends: the connection is ended at once, an answer the
        // client has not read yet is lost.
        End::Stopped => log(&format!("WARN cli: answer may be lost status={} reason=stop", a.status.as_str())),
        End::TimedOut => log(&format!("WARN cli: client did not close status={} reason=timeout", a.status.as_str())),
        End::Failed(e) => log(&format!("WARN cli: connection end failed status={} err={}", a.status.as_str(), e)),
    }
}

fn pipe_for(exe_path: &Path) -> Result<PipeServer, String> {
    let identity = win::file_identity(exe_path).map_err(|e| format!("identity err={}", e))?;
    PipeServer::create(&win::pipe_name(&identity)).map_err(|e| format!("pipe err={}", e))
}

// ---------------------------------------------------------------------------
// Session server
// ---------------------------------------------------------------------------

/// A request waiting for the UI thread.
pub struct Incoming {
    pub request: Request,
    pub client_pid: Option<u32>,
    reply: mpsc::Sender<Answer>,
}

impl Incoming {
    pub fn reply(self, a: Answer) {
        // The pipe thread is gone only when the session ends.
        let _ = self.reply.send(a);
    }
}

/// The request waiting for the UI thread, and whether the UI thread still
/// takes requests (`closed` once the session's message loop has ended).
struct Inbox {
    closed: bool,
    item: Option<Incoming>,
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox { closed: false, item: None });

fn inbox() -> std::sync::MutexGuard<'static, Inbox> {
    INBOX.lock().unwrap_or_else(|p| p.into_inner())
}

/// The request posted with `WM_COMMAND_REQUEST`, once.
pub fn take_incoming() -> Option<Incoming> {
    inbox().item.take()
}

/// How often the pipe thread, waiting for the UI thread, looks whether the
/// session still takes requests.
const UI_POLL: Duration = Duration::from_millis(200);

/// The server of an open session; stopped when dropped.
pub struct SessionServer {
    stop: StopHandle,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SessionServer {
    fn drop(&mut self) {
        // The message loop has ended: no request is taken any more. Closed
        // and emptied under one lock, so a request read meanwhile is either
        // dropped here or refused by `hand_to_ui`; its wait ends either way
        // (the pipe thread looks at `closed`), and the join returns.
        {
            let mut inbox = inbox();
            inbox.closed = true;
            inbox.item = None;
        }
        self.stop.stop();
        if let Some(t) = self.thread.take() {
            if t.join().is_err() {
                log("WARN cli: server thread panicked");
            }
        }
    }
}

/// Start the server of the session of `exe_path`, whose main window is
/// `hwnd`. `None`: not started (logged); the session works without it.
pub fn start_session_server(exe_path: &Path, hwnd: isize) -> Option<SessionServer> {
    let server = match pipe_for(exe_path) {
        Ok(s) => s,
        Err(reason) => {
            log(&format!("WARN cli: server not started reason={}", reason));
            return None;
        }
    };
    let stop = server.stop_handle();
    inbox().closed = false;
    let thread = std::thread::Builder::new()
        .name("command-server".into())
        .spawn(move || serve_session(server, hwnd))
        .map_err(|e| log(&format!("WARN cli: server not started reason=thread err={}", e)))
        .ok()?;
    eprintln!("INFO cli: server started mode=session");
    Some(SessionServer { stop, thread: Some(thread) })
}

/// The pipe thread of a session. It returns only on the stop event, so the
/// pipe (and the stop event `SessionServer` signals) lives until then.
fn serve_session(server: PipeServer, hwnd: isize) {
    loop {
        match server.accept(None) {
            Ok(Wait::Done(())) => {}
            Ok(_) => return,
            Err(e) => {
                // A client gone before the connection was made, or another
                // failure: the server goes on after a pause a stop ends.
                log(&format!("WARN cli: accept failed err={}", e));
                server.disconnect();
                if server.stopped_within(Duration::from_secs(1)) {
                    return;
                }
                continue;
            }
        }
        let started = Instant::now();
        let client_pid = server.client_pid();
        match receive(&server) {
            Ok(request) => {
                log(&format!(
                    "INFO cli: request op={} source={} client_pid={} mode=session",
                    protocol::OP_VAULT_ADD,
                    request.source.as_str(),
                    client_pid.map_or_else(|| "?".to_string(), |p| p.to_string())
                ));
                let a = hand_to_ui(request, client_pid, hwnd);
                send_and_end(&server, &a, started);
            }
            Err(Some(a)) => send_and_end(&server, &a, started),
            Err(None) => server.disconnect(),
        }
    }
}

fn hand_to_ui(request: Request, client_pid: Option<u32>, hwnd: isize) -> Answer {
    let (tx, rx) = mpsc::channel();
    {
        let mut inbox = inbox();
        if inbox.closed {
            return failed(get("cli.answer.session_ended"));
        }
        inbox.item = Some(Incoming { request, client_pid, reply: tx });
    }
    let posted = unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(windows::Win32::Foundation::HWND(hwnd as *mut _)),
            WM_COMMAND_REQUEST,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        )
    };
    if let Err(e) = posted {
        drop(take_incoming());
        log(&format!("WARN cli: request not handed to the window err={}", e));
        return failed(get("cli.answer.session_ended"));
    }
    // No time limit while the session lives: the user may take time to
    // answer the question. The end of the session ends the wait.
    wait_for_ui(&rx, &|| inbox().closed)
}

/// The UI thread's answer, or `session_ended` once `closed()` holds (the
/// message loop ended with the request never taken) or the answer's sender
/// is gone.
fn wait_for_ui(rx: &mpsc::Receiver<Answer>, closed: &dyn Fn() -> bool) -> Answer {
    loop {
        match rx.recv_timeout(UI_POLL) {
            Ok(a) => return a,
            Err(mpsc::RecvTimeoutError::Timeout) if !closed() => continue,
            Err(_) => return failed(get("cli.answer.session_ended")),
        }
    }
}

// ---------------------------------------------------------------------------
// Command mode
// ---------------------------------------------------------------------------

/// `LockNote.exe --command-server`, once the single-instance mutex and the
/// swap lock are held: serve one request, then end the way a session ends
/// (`finish_exit_once`). Returns the process exit code.
pub fn run_command_mode(exe_path: &Path) -> i32 {
    let server = match pipe_for(exe_path) {
        Ok(s) => s,
        Err(reason) => {
            log(&format!("WARN cli: server not started reason={}", reason));
            crate::storage::release_swap_lock();
            return crate::features::cli::exit::FAILED;
        }
    };
    eprintln!("INFO cli: server started mode=command");
    match server.accept(Some(COMMAND_ACCEPT_TIMEOUT)) {
        Ok(Wait::Done(())) => {}
        other => {
            log(&format!("WARN cli: refused reason=no_client detail={:?}", other));
            // Nothing was read or written: the lock is handed back as is.
            crate::storage::release_swap_lock();
            return crate::features::cli::exit::FAILED;
        }
    }
    let started = Instant::now();
    let client_pid = server.client_pid();
    let a = match receive(&server) {
        Ok(request) => {
            log(&format!(
                "INFO cli: request op={} source={} client_pid={} mode=command",
                protocol::OP_VAULT_ADD,
                request.source.as_str(),
                client_pid.map_or_else(|| "?".to_string(), |p| p.to_string())
            ));
            super::init_gui();
            command_add(exe_path, request)
        }
        Err(Some(a)) => a,
        Err(None) => {
            crate::storage::release_swap_lock();
            return crate::features::cli::exit::FAILED;
        }
    };
    send_and_end(&server, &a, started);
    // The pipe goes before the swap: a client looking for it meanwhile
    // finds the swap lock and waits, instead of a busy pipe.
    drop(server);
    // The save written above is promoted over the exe by the swap helper,
    // as at the end of any session.
    super::finish_exit_once(exe_path, |_| {});
    a.status.exit_code()
}

/// §10f "Application closed", step 2: the pending save outcomes the command
/// mode does not settle (it never asks).
fn pending_refusal(outcome: &Result<crate::storage::PendingDecision, String>) -> Option<Answer> {
    use crate::storage::PendingDecision;
    let reason = match outcome {
        Ok(PendingDecision::Conflict { .. }) => "conflict".to_string(),
        Ok(PendingDecision::TmpUnreadable(_)) => "tmp_unreadable".to_string(),
        Ok(PendingDecision::ExeUnreadable(_)) => "exe_unreadable".to_string(),
        Err(detail) => format!("settle err={}", detail),
        Ok(_) => return None,
    };
    log(&format!("WARN cli: refused reason=pending_save detail={}", reason));
    Some(answer(Status::PendingSave, get("cli.answer.pending_save")))
}

/// §10f "Application closed", steps 2 to 6.
fn command_add(exe_path: &Path, request: Request) -> Answer {
    if let Some(a) = pending_refusal(&crate::storage::settle_pending_at_startup(exe_path)) {
        return a;
    }
    let raw = match crate::storage::open_session(exe_path) {
        Ok(Some(raw)) => raw,
        Ok(None) => {
            log("WARN cli: refused reason=no_note");
            return answer(Status::NoNote, get("cli.answer.no_note"));
        }
        Err(detail) => {
            log(&format!("WARN cli: failed stage=open err={}", detail));
            return failed(&detail);
        }
    };
    let (_hint, encrypted) = crate::storage::split_hint_and_encrypted(&raw);
    let line = get("cli.unlock.request").replace("{name}", request.name.trim()).replace("{category}", request.category.trim());
    let Some((password, opened)) = crate::ui::dialogs::unlock::show_for_command(&encrypted, &line) else {
        return answer(Status::Cancelled, get("cli.answer.cancelled"));
    };
    // Both outcomes of `open_decrypted` set it (exactly one runs).
    let out = std::cell::RefCell::new(None);
    let exe = exe_path.display().to_string();
    super::startup_flow::open_decrypted(
        opened,
        &exe,
        |mut settings, note_text, slots| {
            super::apply_note_language(&settings);
            if settings.totp_2fa && !settings.totp_2fa_secret.is_empty() {
                let verified = super::dialogs::totp_verify::TotpVerifyDialog::show(&settings.totp_2fa_secret);
                if !verified {
                    zeroize::Zeroize::zeroize(&mut settings.totp_2fa_secret);
                    *out.borrow_mut() = Some(answer(Status::Cancelled, get("cli.answer.cancelled")));
                    return;
                }
            }
            *out.borrow_mut() = Some(write_added(exe_path, &settings, &note_text, &request, &password, slots.as_ref()));
            zeroize::Zeroize::zeroize(&mut settings.totp_2fa_secret);
        },
        |log_line, message| {
            log(log_line);
            *out.borrow_mut() = Some(failed(message));
        },
    );
    out.into_inner().expect("open_decrypted calls exactly one of its outcomes")
}

/// Step 5 and 6: the note with the secret, sealed (`seal_added`), written.
fn write_added(
    exe_path: &Path,
    settings: &crate::settings::Settings,
    note_text: &str,
    request: &Request,
    password: &str,
    slots: Option<&crate::features::duress::SlotContext>,
) -> Answer {
    let sealed = match seal_added(settings, note_text, request, password, slots, crate::features::duress::DEFAULT_KDF) {
        Ok(s) => s,
        Err(a) => return a,
    };
    if let Err(e) = crate::storage::write_data(exe_path, &sealed.payload) {
        log(&format!("WARN cli: failed stage=write err={}", e));
        return failed(&e.to_string());
    }
    answer(Status::Ok, get("cli.answer.ok").replace("{name}", &sealed.name).replace("{category}", &sealed.category))
}

/// What `seal_added` hands to the writer.
pub(crate) struct Sealed {
    pub payload: Vec<u8>,
    /// As stored: trimmed, the note's spelling of the category.
    pub name: String,
    pub category: String,
}

/// The payload to write: the note with the secret (`vault_add::add_to_note`),
/// compressed under the write cap, sealed as a save seals it
/// (`duress::seal_payload` with the slots of the slot that opened: the other
/// slot is written back as it was read). `Err`: the answer to send.
pub(crate) fn seal_added(
    settings: &crate::settings::Settings,
    note_text: &str,
    request: &Request,
    password: &str,
    slots: Option<&crate::features::duress::SlotContext>,
    kdf: crate::features::duress::Kdf,
) -> Result<Sealed, Answer> {
    let given = &request.value;
    let added = crate::features::vault_add::add_to_note(
        settings,
        note_text,
        &request.name,
        &request.category,
        |s| match request.source {
            Source::Generate => crate::features::vault_add::generate_value(s),
            Source::Stdin => Ok(Zeroizing::new(given.to_string())),
        },
        crate::features::vault::now_unix(),
        &crate::ui::vault_panel::same_category_name,
    )
    .map_err(|refusal| {
        log(&format!("WARN cli: refused {} mode=command", refusal.log_detail()));
        answer(refusal.status(), refusal.message(request.name.trim(), request.category.trim()))
    })?;
    let compressed = match crate::features::compression::compress_bounded(&added.text, crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES) {
        Ok(c) => Zeroizing::new(c),
        Err(crate::features::compression::CompressError::TooLarge { size, limit }) => {
            // The save's own refusal and text (`file_ops::save_refused_too_large`).
            log(&format!("WARN cli: failed stage=compress reason=too_large size={} limit={}", size, limit));
            const MIB: usize = 1024 * 1024;
            return Err(failed(
                &get("save.error.too_large").replace("{size}", &size.div_ceil(MIB).to_string()).replace("{limit}", &(limit / MIB).to_string()),
            ));
        }
    };
    let (name, category) = (added.name, added.category);
    drop(added.text);
    let payload = crate::features::duress::seal_payload(&compressed, password, slots, kdf).map_err(|e| {
        log(&format!("WARN cli: failed stage=encrypt err={}", e));
        failed(&e.to_string())
    })?;
    Ok(Sealed { payload, name, category })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::duress;
    use crate::settings::Settings;

    const FAST: duress::Kdf = (8, 1, 1);
    const REAL_PW: &str = "real password 1";
    const DECOY_PW: &str = "groceries-2026";

    fn request(name: &str, source: Source, value: &str) -> Request {
        Request {
            name: name.into(),
            category: "general".into(),
            source,
            client: "test".into(),
            value: Zeroizing::new(value.into()),
        }
    }

    /// What `payload` holds under `password`: the note's secrets as
    /// (name, value, category).
    fn secrets_under(payload: &[u8], password: &str) -> Vec<(String, String, String)> {
        let opened = duress::open(payload, password).expect("opens");
        let (settings, note) = duress::decode_opened(&opened.text, opened.slots.as_ref()).expect("decodes");
        let cats = crate::features::vault::categories::effective(&settings.vault_categories);
        crate::features::payload::parse_payload(&note, &cats)
            .secrets
            .iter()
            .map(|s| (s.name.clone(), s.value.clone(), s.category.clone()))
            .collect()
    }

    fn body(note: &str) -> String {
        crate::features::compression::compress(&Settings::default().serialize(note)).unwrap()
    }

    #[test]
    fn a_single_blob_note_gets_the_secret_and_opens_with_its_password() {
        let note = crate::features::payload::compose(
            &[crate::features::tabs::NoteTab::with_content("Note 1", "hello", None)],
            &[],
            &[crate::features::vault::SecretEntry::in_category("gmail", "pw1", "General")],
            &[],
            &Default::default(),
        );
        let payload = seal_added(&Settings::default(), &note, &request(" k ", Source::Stdin, "v
w"), REAL_PW, None, FAST).ok().unwrap().payload;
        assert_eq!(
            secrets_under(&payload, REAL_PW),
            vec![("gmail".into(), "pw1".into(), "General".into()), ("k".into(), "v
w".into(), "General".into())]
        );
    }

    /// With a duress password: the secret goes into the slot that opened,
    /// the other slot is written back as it was read, both still open.
    #[test]
    fn only_the_slot_that_opened_changes() {
        let (payload, _) = duress::enable(&body("the real notes"), REAL_PW, &body("milk"), DECOY_PW, None, FAST).unwrap();
        for (opened_with, other_pw) in [(REAL_PW, DECOY_PW), (DECOY_PW, REAL_PW)] {
            let opened = duress::open(&payload, opened_with).unwrap();
            let (settings, note) = duress::decode_opened(&opened.text, opened.slots.as_ref()).unwrap();
            let before_other = secrets_under(&payload, other_pw);
            let out = seal_added(&settings, &note, &request("k", Source::Generate, ""), opened_with, opened.slots.as_ref(), FAST).ok().unwrap().payload;
            let mine = secrets_under(&out, opened_with);
            assert_eq!(mine.len(), 1, "{opened_with}: the secret added");
            assert_eq!(mine[0].0, "k");
            assert!(!mine[0].1.is_empty(), "a generated value");
            assert_eq!(secrets_under(&out, other_pw), before_other, "{opened_with}: the other slot untouched");
            let [a0, a1] = duress::split(&payload).unwrap();
            let [b0, b1] = duress::split(&out).unwrap();
            let other = 1 - opened.slots.as_ref().unwrap().own();
            assert_eq!([b0, b1][other], [a0, a1][other], "{opened_with}: the other slot's bytes as read");
        }
    }

    /// The pending-save outcomes the command mode refuses (it never asks),
    /// and the ones it goes on with, as a normal start does.
    #[test]
    fn a_pending_save_to_settle_is_refused_and_the_rest_goes_on() {
        use crate::storage::{ConflictCause, PendingDecision};
        let now = std::time::SystemTime::now();
        let refused = [
            Ok(PendingDecision::Conflict { tmp_modified: now, exe_modified: now, exe_has_data: true, cause: ConflictCause::ExeChanged }),
            Ok(PendingDecision::TmpUnreadable("x".into())),
            Ok(PendingDecision::ExeUnreadable("x".into())),
            Err("io".to_string()),
        ];
        for outcome in &refused {
            assert_eq!(pending_refusal(outcome).map(|a| a.status), Some(Status::PendingSave));
        }
        for outcome in [Ok(PendingDecision::None), Ok(PendingDecision::Stale), Ok(PendingDecision::Promote)] {
            assert!(pending_refusal(&outcome).is_none());
        }
    }

    /// The end of the session ends the pipe thread's wait for the UI thread
    /// (a request read as the message loop ended is never taken): the
    /// session's exit cannot hang on it.
    #[test]
    fn the_wait_for_the_window_ends_with_the_session() {
        let (tx, rx) = mpsc::channel::<Answer>();
        let closed = std::sync::atomic::AtomicBool::new(false);
        let t0 = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                closed.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            let a = wait_for_ui(&rx, &|| closed.load(std::sync::atomic::Ordering::SeqCst));
            assert_eq!(a.status, Status::Failed);
        });
        assert!(t0.elapsed() < Duration::from_secs(3));
        drop(tx);
        // An answer that comes is returned; a sender gone ends the wait too.
        let (tx, rx) = mpsc::channel::<Answer>();
        tx.send(answer(Status::Ok, "m")).unwrap();
        assert_eq!(wait_for_ui(&rx, &|| false).status, Status::Ok);
        drop(tx);
        assert_eq!(wait_for_ui(&rx, &|| false).status, Status::Failed);
    }

    /// The channel logs to `cli.log`, never to the swap log: a recent swap
    /// log makes the next start write a note in the crash log next to the exe.
    #[test]
    fn the_channel_logs_apart_from_the_swap_log() {
        let dir = std::env::temp_dir().join(format!("locknote-cli-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::storage::log_cli_event_in(&dir, "INFO cli: answered status=ok ms=1").unwrap();
        let text = std::fs::read_to_string(dir.join(crate::storage::CLI_LOG_NAME)).unwrap();
        assert!(text.ends_with("] INFO cli: answered status=ok ms=1
"), "{text}");
        assert!(!dir.join(crate::storage::SWAP_LOG_NAME).exists());
        let _ = std::fs::remove_dir_all(&dir);
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/command_server.rs"));
        let ops = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/editor/command_ops.rs"));
        for (name, text) in [("command_server", &src), ("command_ops", &ops)] {
            assert!(!text.contains(&format!("log_{}_event(", "swap")), "{name} writes to the swap log");
        }
    }

    #[test]
    fn a_refused_request_writes_nothing_and_says_why() {
        let note = crate::features::payload::compose(
            &[crate::features::tabs::NoteTab::with_content("Note 1", "x", None)],
            &[],
            &[crate::features::vault::SecretEntry::in_category("k", "v", "General")],
            &[],
            &Default::default(),
        );
        let a = seal_added(&Settings::default(), &note, &request("K", Source::Stdin, "v2"), REAL_PW, None, FAST).err().unwrap();
        assert_eq!(a.status, Status::Duplicate);
        assert!(!a.message.contains("v2"), "never the value");
    }
}
