// Windows side of the command channel (docs/SPEC.md §10f "Channel"): file
// identity and pipe name, the pipe server of `LockNote.exe` and the client
// of `locknote-cli`, process checks.
//
// The server pipe is opened overlapped so every wait has a bound or a stop
// event (the session's server thread is stopped at exit); the client is
// synchronous: it waits for the answer as long as the server lives (the
// user may be typing the password), and the end of the server breaks the
// pipe. Nothing here logs: the callers log statuses, never the content.

use std::io;
use std::path::Path;
use std::time::Duration;

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_MORE_DATA,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, ERROR_SUCCESS, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    SetEntriesInAclW, EXPLICIT_ACCESS_W, SET_ACCESS, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use windows::Win32::Security::{
    GetTokenInformation, InitializeSecurityDescriptor, SetSecurityDescriptorDacl, TokenUser, ACL, NO_INHERITANCE,
    PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, ReadFile, WriteFile,
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    FILE_FLAGS_AND_ATTRIBUTES, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Console::{GetConsoleMode, GetStdHandle, CONSOLE_MODE, STD_INPUT_HANDLE};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, SetNamedPipeHandleState, WaitNamedPipeW, PIPE_READMODE_MESSAGE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenMutexW, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    WaitForMultipleObjects, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use zeroize::Zeroizing;

/// Name of the single-instance mutex of `LockNote.exe` (`main.rs`).
pub const INSTANCE_MUTEX: &str = "LockNote_SingleInstance_Mutex";

/// Pipe buffer sizes (a request is read in several chunks when larger).
const PIPE_BUFFER: u32 = 64 * 1024;

fn win_error(what: &str, e: windows::core::Error) -> io::Error {
    io::Error::other(format!("{}: {}", what, e))
}

fn last_error(what: &str) -> io::Error {
    io::Error::other(format!("{}: error {}", what, unsafe { GetLastError() }.0))
}

/// A handle closed on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// File identity and names
// ---------------------------------------------------------------------------

/// Identity of a file whatever the path that names it (`Y:\…` or
/// `\\server\share\…`): the volume serial number and the 128-bit file id
/// (`FileIdInfo`), or, where the volume does not give it, the volume serial
/// and the 64-bit file index of `GetFileInformationByHandle`. Both programs
/// use this function, so they read the same identity for the same file.
pub fn file_identity(path: &Path) -> io::Result<[u8; 25]> {
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(path.as_os_str()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_MODE(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0),
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(|e| win_error("CreateFileW", e))?;
    let handle = Owned(handle);
    let mut out = [0u8; 25];
    let mut info = FILE_ID_INFO::default();
    let by_id = unsafe {
        GetFileInformationByHandleEx(handle.0, FileIdInfo, (&mut info as *mut FILE_ID_INFO).cast(), std::mem::size_of::<FILE_ID_INFO>() as u32)
    };
    if by_id.is_ok() {
        out[0] = 1;
        out[1..9].copy_from_slice(&info.VolumeSerialNumber.to_le_bytes());
        out[9..25].copy_from_slice(&info.FileId.Identifier);
        return Ok(out);
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(handle.0, &mut info) }.map_err(|e| win_error("GetFileInformationByHandle", e))?;
    out[0] = 2;
    out[1..5].copy_from_slice(&info.dwVolumeSerialNumber.to_le_bytes());
    out[5..9].copy_from_slice(&info.nFileIndexHigh.to_le_bytes());
    out[9..13].copy_from_slice(&info.nFileIndexLow.to_le_bytes());
    Ok(out)
}

/// `\\.\pipe\LockNote_Cmd_{id}`: first 8 bytes of SHA-256 of the identity.
pub fn pipe_name(identity: &[u8; 25]) -> String {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(identity);
    let id: String = hash[..8].iter().map(|b| format!("{:02x}", b)).collect();
    format!(r"\\.\pipe\LockNote_Cmd_{}", id)
}

/// Whether a named mutex exists (some process holds a handle on it). A
/// mutex that exists but cannot be opened (access denied) exists.
pub fn mutex_exists(name: &str) -> bool {
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name)) } {
        Ok(h) => {
            drop(Owned(h));
            true
        }
        Err(e) => e.code() != ERROR_FILE_NOT_FOUND.to_hresult(),
    }
}

/// Full path of the image of process `pid`.
pub fn process_image(pid: u32) -> io::Result<std::path::PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(|e| win_error("OpenProcess", e))?;
    let handle = Owned(handle);
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(handle.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }
        .map_err(|e| win_error("QueryFullProcessImageNameW", e))?;
    Ok(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// Whether standard input is a console (nothing piped). A pipe, a file or
/// the NUL device is not.
pub fn stdin_is_console() -> bool {
    unsafe {
        match GetStdHandle(STD_INPUT_HANDLE) {
            Ok(h) if !h.is_invalid() => {
                let mut mode = CONSOLE_MODE::default();
                GetConsoleMode(h, &mut mode).is_ok()
            }
            _ => false,
        }
    }
}

/// Let process `pid` bring its window to the front (the confirmation).
pub fn allow_foreground(pid: u32) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
}

// ---------------------------------------------------------------------------
// Security descriptor: the current user only
// ---------------------------------------------------------------------------

/// A security descriptor whose DACL grants the current user only. Owns the
/// buffers the descriptor points to.
struct UserOnly {
    _token_user: Vec<u64>,
    acl: *mut ACL,
    sd: Box<SECURITY_DESCRIPTOR>,
}

impl Drop for UserOnly {
    fn drop(&mut self) {
        if !self.acl.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.acl.cast())));
            }
        }
    }
}

fn user_only() -> io::Result<UserOnly> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(|e| win_error("OpenProcessToken", e))?;
        let token = Owned(token);
        let mut len = 0u32;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut len);
        // u64 buffer: TOKEN_USER holds a pointer and needs its alignment.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len)
            .map_err(|e| win_error("GetTokenInformation", e))?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let access = EXPLICIT_ACCESS_W {
            grfAccessPermissions: GENERIC_ALL.0,
            grfAccessMode: SET_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: PWSTR(user.User.Sid.0.cast()),
                ..Default::default()
            },
        };
        let mut acl: *mut ACL = std::ptr::null_mut();
        let rc = SetEntriesInAclW(Some(&[access]), None, &mut acl);
        if rc != ERROR_SUCCESS {
            return Err(io::Error::other(format!("SetEntriesInAclW: error {}", rc.0)));
        }
        let mut out = UserOnly { _token_user: buf, acl, sd: Box::new(SECURITY_DESCRIPTOR::default()) };
        let psd = PSECURITY_DESCRIPTOR((&mut *out.sd as *mut SECURITY_DESCRIPTOR).cast());
        // SECURITY_DESCRIPTOR_REVISION = 1
        InitializeSecurityDescriptor(psd, 1).map_err(|e| win_error("InitializeSecurityDescriptor", e))?;
        SetSecurityDescriptorDacl(psd, true, Some(out.acl), false).map_err(|e| win_error("SetSecurityDescriptorDacl", e))?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

/// How a wait of the server ended.
#[derive(PartialEq)]
pub enum Wait<T> {
    Done(T),
    TimedOut,
    Stopped,
}

// By hand: the variant only, never what it carries (a request's bytes).
impl<T> std::fmt::Debug for Wait<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Wait::Done(_) => "Done",
            Wait::TimedOut => "TimedOut",
            Wait::Stopped => "Stopped",
        })
    }
}

/// The pipe of `LockNote.exe`: created first (`FILE_FLAG_FIRST_PIPE_INSTANCE`,
/// a pipe already there is never joined), one instance, message mode, local
/// clients only, the current user only.
pub struct PipeServer {
    pipe: Owned,
    event: Owned,
    stop: Owned,
}

// The handles are used by one thread at a time (moved to the server thread).
unsafe impl Send for PipeServer {}

/// Signals a server's stop event from another thread.
#[derive(Clone, Copy)]
pub struct StopHandle(isize);

unsafe impl Send for StopHandle {}

impl StopHandle {
    pub fn stop(self) {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(HANDLE(self.0 as *mut _));
        }
    }
}

impl PipeServer {
    pub fn create(name: &str) -> io::Result<PipeServer> {
        let security = user_only()?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&*security.sd as *const SECURITY_DESCRIPTOR) as *mut _,
            bInheritHandle: false.into(),
        };
        let pipe = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(name),
                FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX.0 | FILE_FLAG_FIRST_PIPE_INSTANCE.0 | FILE_FLAG_OVERLAPPED.0),
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                PIPE_BUFFER,
                PIPE_BUFFER,
                0,
                Some(&sa),
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(last_error("CreateNamedPipeW"));
        }
        let pipe = Owned(pipe);
        let event = Owned(unsafe { CreateEventW(None, true, false, None) }.map_err(|e| win_error("CreateEventW", e))?);
        let stop = Owned(unsafe { CreateEventW(None, true, false, None) }.map_err(|e| win_error("CreateEventW", e))?);
        Ok(PipeServer { pipe, event, stop })
    }

    pub fn stop_handle(&self) -> StopHandle {
        StopHandle(self.stop.0 .0 as isize)
    }

    /// Wait for an overlapped operation started with `ov`: done, the
    /// timeout (`None`: none), or the stop event. A timed-out or stopped
    /// operation is cancelled and waited for before returning (the buffer
    /// it writes into may be dropped then).
    fn finish(&self, ov: &mut OVERLAPPED, started: windows::core::Result<()>, timeout: Option<Duration>) -> io::Result<Wait<u32>> {
        if let Err(e) = started {
            if e.code() == ERROR_PIPE_CONNECTED.to_hresult() {
                return Ok(Wait::Done(0));
            }
            if e.code() != ERROR_IO_PENDING.to_hresult() && e.code() != ERROR_MORE_DATA.to_hresult() {
                return Err(io::Error::from_raw_os_error((e.code().0 & 0xFFFF) as i32));
            }
        }
        let ms = timeout.map_or(u32::MAX, |d| d.as_millis().min(u32::MAX as u128 - 1) as u32);
        let r = unsafe { WaitForMultipleObjects(&[self.event.0, self.stop.0], false, ms) };
        let mut n = 0u32;
        if r == WAIT_OBJECT_0 {
            return match unsafe { GetOverlappedResult(self.pipe.0, ov, &mut n, false) } {
                Ok(()) => Ok(Wait::Done(n)),
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => Ok(Wait::Done(n | MORE_DATA_FLAG)),
                Err(e) => Err(io::Error::from_raw_os_error((e.code().0 & 0xFFFF) as i32)),
            };
        }
        unsafe {
            let _ = CancelIoEx(self.pipe.0, Some(ov));
            let _ = GetOverlappedResult(self.pipe.0, ov, &mut n, true);
        }
        if r == WAIT_TIMEOUT {
            Ok(Wait::TimedOut)
        } else if r.0 == WAIT_OBJECT_0.0 + 1 {
            Ok(Wait::Stopped)
        } else {
            Err(last_error("WaitForMultipleObjects"))
        }
    }

    fn overlapped(&self) -> OVERLAPPED {
        unsafe {
            let _ = windows::Win32::System::Threading::ResetEvent(self.event.0);
        }
        OVERLAPPED { hEvent: self.event.0, ..Default::default() }
    }

    /// Wait for a client.
    pub fn accept(&self, timeout: Option<Duration>) -> io::Result<Wait<()>> {
        let mut ov = self.overlapped();
        let started = unsafe { ConnectNamedPipe(self.pipe.0, Some(&mut ov)) };
        Ok(match self.finish(&mut ov, started, timeout)? {
            Wait::Done(_) => Wait::Done(()),
            Wait::TimedOut => Wait::TimedOut,
            Wait::Stopped => Wait::Stopped,
        })
    }

    /// PID of the connected client (indicative: shown, never trusted).
    pub fn client_pid(&self) -> Option<u32> {
        let mut pid = 0u32;
        unsafe { GetNamedPipeClientProcessId(self.pipe.0, &mut pid) }.ok().map(|_| pid)
    }

    /// Read one message of at most `limit` bytes, within `timeout` as a
    /// whole. Over the limit: an error, the rest left unread.
    pub fn read_message(&self, limit: usize, timeout: Duration) -> io::Result<Wait<Zeroizing<Vec<u8>>>> {
        let deadline = std::time::Instant::now() + timeout;
        // Reserved at once: a buffer that grows leaves copies of the value
        // behind in freed memory.
        let mut out = Zeroizing::new(Vec::with_capacity(limit));
        let mut chunk = Zeroizing::new(vec![0u8; PIPE_BUFFER as usize]);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let mut ov = self.overlapped();
            let started = unsafe { ReadFile(self.pipe.0, Some(&mut chunk[..]), None, Some(&mut ov)) };
            let n = match self.finish(&mut ov, started, Some(left))? {
                Wait::Done(n) => n,
                Wait::TimedOut => return Ok(Wait::TimedOut),
                Wait::Stopped => return Ok(Wait::Stopped),
            };
            let more = n & MORE_DATA_FLAG != 0;
            let n = (n & !MORE_DATA_FLAG) as usize;
            if out.len() + n > limit {
                return Err(io::Error::other("message over the limit"));
            }
            out.extend_from_slice(&chunk[..n]);
            if !more {
                return Ok(Wait::Done(out));
            }
        }
    }

    /// Write one message.
    pub fn write_message(&self, bytes: &[u8], timeout: Duration) -> io::Result<Wait<()>> {
        let mut ov = self.overlapped();
        let started = unsafe { WriteFile(self.pipe.0, Some(bytes), None, Some(&mut ov)) };
        Ok(match self.finish(&mut ov, started, Some(timeout))? {
            Wait::Done(n) if n as usize == bytes.len() => Wait::Done(()),
            Wait::Done(_) => return Err(io::Error::other("short write")),
            Wait::TimedOut => Wait::TimedOut,
            Wait::Stopped => Wait::Stopped,
        })
    }

    /// Whether the stop event is set within `d` (a pause between two
    /// failed accepts that a stop ends at once).
    pub fn stopped_within(&self, d: Duration) -> bool {
        let ms = d.as_millis().min(u32::MAX as u128 - 1) as u32;
        match unsafe { windows::Win32::System::Threading::WaitForSingleObject(self.stop.0, ms) } {
            r if r == WAIT_OBJECT_0 => true,
            r if r == WAIT_TIMEOUT => false,
            // The wait itself failed: still a pause, so a caller retrying in
            // a loop does not spin.
            _ => {
                std::thread::sleep(d);
                false
            }
        }
    }

    /// End the connection after an answer, ready for the next client. The
    /// answer is written into the pipe, not read yet: `DisconnectNamedPipe`
    /// right away would throw it away (the client's read then fails with
    /// "no process is on the other end"). So wait, at most `timeout`, for
    /// the client to close its end once it has read the answer; a client
    /// sends nothing more, so the read that waits ends with the broken pipe.
    pub fn end(&self, timeout: Duration) -> End {
        let mut byte = [0u8; 1];
        let mut ov = self.overlapped();
        let started = unsafe { ReadFile(self.pipe.0, Some(&mut byte[..]), None, Some(&mut ov)) };
        let end = match self.finish(&mut ov, started, Some(timeout)) {
            Err(e) if matches!(e.raw_os_error(), Some(c) if c == ERROR_BROKEN_PIPE.0 as i32 || c == ERROR_PIPE_NOT_CONNECTED.0 as i32) => {
                End::ClientClosed
            }
            Err(e) => End::Failed(e.to_string()),
            Ok(Wait::Done(_)) => End::Failed("data after the request".to_string()),
            Ok(Wait::TimedOut) => End::TimedOut,
            Ok(Wait::Stopped) => End::Stopped,
        };
        self.disconnect();
        end
    }

    /// End the connection, ready for the next client.
    pub fn disconnect(&self) {
        unsafe {
            let _ = DisconnectNamedPipe(self.pipe.0);
        }
    }
}

/// How `PipeServer::end` found the client.
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    ClientClosed,
    TimedOut,
    Stopped,
    Failed(String),
}

/// Set on a byte count by `finish` when the message has more to read
/// (`ERROR_MORE_DATA`); a count never reaches it (buffers are 64 KiB).
const MORE_DATA_FLAG: u32 = 1 << 31;

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// The client end, synchronous. Opened with an identification-only
/// impersonation level: the server can learn who calls, never act as them.
pub struct PipeClient {
    pipe: Owned,
}

/// What `PipeClient::connect` found.
pub enum Connect {
    Open(PipeClient),
    /// No such pipe.
    Missing,
    /// The pipe serves another client (another command) all along the wait.
    Busy,
}

impl PipeClient {
    /// Connect to `name`, waiting up to `busy_wait` while another client
    /// uses it.
    pub fn connect(name: &str, busy_wait: Duration) -> io::Result<Connect> {
        let wide = HSTRING::from(name);
        let deadline = std::time::Instant::now() + busy_wait;
        loop {
            let opened = unsafe {
                CreateFileW(
                    &wide,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_MODE(0),
                    None,
                    OPEN_EXISTING,
                    FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | SECURITY_IDENTIFICATION.0),
                    None,
                )
            };
            match opened {
                Ok(h) => {
                    let pipe = Owned(h);
                    let mode = PIPE_READMODE_MESSAGE;
                    unsafe { SetNamedPipeHandleState(pipe.0, Some(&mode), None, None) }
                        .map_err(|e| win_error("SetNamedPipeHandleState", e))?;
                    return Ok(Connect::Open(PipeClient { pipe }));
                }
                Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(Connect::Missing),
                Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        return Ok(Connect::Busy);
                    }
                    let ms = left.as_millis().min(u32::MAX as u128) as u32;
                    let _ = unsafe { WaitNamedPipeW(&wide, ms) };
                }
                Err(e) => return Err(win_error("CreateFileW", e)),
            }
        }
    }

    pub fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0u32;
        unsafe { GetNamedPipeServerProcessId(self.pipe.0, &mut pid) }.map_err(|e| win_error("GetNamedPipeServerProcessId", e))?;
        Ok(pid)
    }

    pub fn write_message(&self, bytes: &[u8]) -> io::Result<()> {
        let mut n = 0u32;
        unsafe { WriteFile(self.pipe.0, Some(bytes), Some(&mut n), None) }.map_err(|e| win_error("WriteFile", e))?;
        if n as usize != bytes.len() {
            return Err(io::Error::other("short write"));
        }
        Ok(())
    }

    /// Read one message of at most `limit` bytes; blocks until it comes or
    /// the server ends (`ErrorKind::BrokenPipe`).
    pub fn read_message(&self, limit: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(limit);
        let mut chunk = vec![0u8; PIPE_BUFFER as usize];
        loop {
            let mut n = 0u32;
            let r = unsafe { ReadFile(self.pipe.0, Some(&mut chunk[..]), Some(&mut n), None) };
            let more = match r {
                Ok(()) => false,
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => true,
                Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the server closed the channel"))
                }
                Err(e) => return Err(win_error("ReadFile", e)),
            };
            if out.len() + n as usize > limit {
                return Err(io::Error::other("message over the limit"));
            }
            out.extend_from_slice(&chunk[..n as usize]);
            if !more {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("locknote-cli-win-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Two paths of one file (the file itself and a hard link) give one
    /// identity and one pipe name; another file another one.
    #[test]
    fn the_identity_follows_the_file_not_the_path() {
        let d = temp_dir("id");
        let a = d.join("LockNote.exe");
        std::fs::write(&a, b"x").unwrap();
        let link = d.join("other name.exe");
        std::fs::hard_link(&a, &link).unwrap();
        let b = d.join("b.exe");
        std::fs::write(&b, b"x").unwrap();
        let id_a = file_identity(&a).unwrap();
        assert_eq!(id_a, file_identity(&link).unwrap());
        assert_eq!(id_a, file_identity(Path::new(&a.to_string_lossy().to_uppercase())).unwrap());
        assert_ne!(id_a, file_identity(&b).unwrap());
        assert_eq!(pipe_name(&id_a), pipe_name(&file_identity(&link).unwrap()));
        assert!(pipe_name(&id_a).starts_with(r"\\.\pipe\LockNote_Cmd_") && pipe_name(&id_a).len() == r"\\.\pipe\LockNote_Cmd_".len() + 16);
        assert!(file_identity(&d.join("missing.exe")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn unique_pipe(tag: &str) -> String {
        format!(r"\\.\pipe\LockNote_Test_{}_{}_{}", tag, std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())
    }

    #[test]
    fn a_message_round_trips_and_a_large_one_too() {
        let name = unique_pipe("rt");
        let server = PipeServer::create(&name).unwrap();
        let big: Vec<u8> = (0..(super::super::protocol::MAX_REQUEST_BYTES - 10)).map(|i| (i % 251) as u8).collect();
        let sent = big.clone();
        let n2 = name.clone();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            assert_eq!(c.server_pid().unwrap(), std::process::id());
            c.write_message(&sent).unwrap();
            c.read_message(1000).unwrap()
        });
        assert_eq!(server.accept(Some(Duration::from_secs(5))).unwrap(), Wait::Done(()));
        assert_eq!(server.client_pid(), Some(std::process::id()));
        let got = match server.read_message(super::super::protocol::MAX_REQUEST_BYTES, Duration::from_secs(5)).unwrap() {
            Wait::Done(b) => b,
            other => panic!("{:?}", other),
        };
        assert_eq!(&got[..], &big[..]);
        assert_eq!(server.write_message(b"answer", Duration::from_secs(5)).unwrap(), Wait::Done(()));
        assert_eq!(client.join().unwrap(), b"answer");
        server.disconnect();
    }

    /// A client slow to read its answer still gets it: the server ends the
    /// connection only once the client has closed its end (or after the
    /// timeout), never while the answer sits unread in the pipe.
    #[test]
    fn a_slow_client_still_reads_the_answer_the_server_ended_on() {
        let name = unique_pipe("slow");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            c.write_message(b"request").unwrap();
            std::thread::sleep(Duration::from_millis(500));
            c.read_message(1000)
        });
        assert_eq!(server.accept(Some(Duration::from_secs(5))).unwrap(), Wait::Done(()));
        assert!(matches!(server.read_message(100, Duration::from_secs(5)).unwrap(), Wait::Done(_)));
        assert_eq!(server.write_message(b"answer", Duration::from_secs(5)).unwrap(), Wait::Done(()));
        let t = std::time::Instant::now();
        let end = server.end(Duration::from_secs(5));
        let waited = t.elapsed();
        assert_eq!(client.join().unwrap().expect("the answer"), b"answer");
        assert_eq!(end, End::ClientClosed);
        assert!(waited >= Duration::from_millis(300), "waited for the client");
    }

    /// A client that never closes its end does not hold the server: the
    /// connection ends at the timeout.
    #[test]
    fn a_client_that_keeps_the_pipe_open_is_dropped_at_the_timeout() {
        let name = unique_pipe("stuck");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            let _ = done_rx.recv();
            drop(c);
        });
        assert_eq!(server.accept(Some(Duration::from_secs(5))).unwrap(), Wait::Done(()));
        let t = std::time::Instant::now();
        assert_eq!(server.end(Duration::from_millis(200)), End::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(3));
        done_tx.send(()).unwrap();
        client.join().unwrap();
    }

    /// A client that sends more after its request is dropped at once, and
    /// the stop event ends the wait at once (a session that ends).
    #[test]
    fn more_data_or_a_stop_ends_the_wait_at_once() {
        let name = unique_pipe("more");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (sent_tx, sent_rx) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            c.write_message(b"more than one byte").unwrap();
            sent_tx.send(()).unwrap();
            let _ = done_rx.recv();
        });
        assert_eq!(server.accept(Some(Duration::from_secs(5))).unwrap(), Wait::Done(()));
        sent_rx.recv().unwrap();
        // Well under the 5 s timeout, whatever the load of the machine.
        let t = std::time::Instant::now();
        assert_eq!(server.end(Duration::from_secs(5)), End::Failed("data after the request".to_string()));
        assert!(t.elapsed() < Duration::from_secs(4));
        done_tx.send(()).unwrap();
        client.join().unwrap();

        let name = unique_pipe("stop");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let (connected_tx, connected_rx) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            connected_tx.send(()).unwrap();
            let _ = done_rx.recv();
            drop(c);
        });
        assert_eq!(server.accept(Some(Duration::from_secs(5))).unwrap(), Wait::Done(()));
        // `accept` returns once the client opened the pipe, before its
        // `connect` set the message mode: stopping then made that call fail
        // ("no process on the other end", 1 run in about 20 under load).
        // Wait until the client is fully connected, as the first half does.
        connected_rx.recv().unwrap();
        server.stop_handle().stop();
        let t = std::time::Instant::now();
        assert_eq!(server.end(Duration::from_secs(5)), End::Stopped);
        assert!(t.elapsed() < Duration::from_secs(4));
        done_tx.send(()).unwrap();
        client.join().unwrap();
    }

    #[test]
    fn a_second_server_on_the_same_name_is_refused() {
        let name = unique_pipe("first");
        let _first = PipeServer::create(&name).unwrap();
        assert!(PipeServer::create(&name).is_err(), "FILE_FLAG_FIRST_PIPE_INSTANCE");
    }

    #[test]
    fn no_pipe_is_none_and_waits_end() {
        assert!(matches!(PipeClient::connect(&unique_pipe("none"), Duration::from_millis(10)).unwrap(), Connect::Missing));
        let server = PipeServer::create(&unique_pipe("wait")).unwrap();
        assert_eq!(server.accept(Some(Duration::from_millis(50))).unwrap(), Wait::TimedOut);
        assert!(!server.stopped_within(Duration::from_millis(10)));
        let stop = server.stop_handle();
        stop.stop();
        assert_eq!(server.accept(None).unwrap(), Wait::Stopped);
        assert!(server.stopped_within(Duration::from_millis(10)));
    }

    /// A second client while the first one holds the only instance: Busy
    /// once the wait is over, never an error.
    #[test]
    fn a_pipe_in_use_is_busy() {
        let name = unique_pipe("busy");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let first = std::thread::spawn(move || matches!(PipeClient::connect(&n2, Duration::from_secs(5)).unwrap(), Connect::Open(_)));
        server.accept(Some(Duration::from_secs(5))).unwrap();
        assert!(first.join().unwrap());
        assert!(matches!(PipeClient::connect(&name, Duration::from_millis(200)).unwrap(), Connect::Busy));
    }

    #[test]
    fn the_debug_of_a_wait_never_shows_its_content() {
        let w: Wait<Zeroizing<Vec<u8>>> = Wait::Done(Zeroizing::new(b"hunter2".to_vec()));
        assert_eq!(format!("{w:?}"), "Done");
    }

    #[test]
    fn a_message_over_the_limit_is_refused() {
        let name = unique_pipe("limit");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            c.write_message(&vec![7u8; 200_000])
        });
        server.accept(Some(Duration::from_secs(5))).unwrap();
        assert!(server.read_message(100_000, Duration::from_secs(5)).is_err());
        // The client's write ends when the server closes the pipe.
        drop(server);
        assert!(client.join().unwrap().is_err(), "the write is broken, not stuck");
    }

    #[test]
    fn the_end_of_the_server_breaks_the_clients_wait() {
        let name = unique_pipe("broken");
        let server = PipeServer::create(&name).unwrap();
        let n2 = name.clone();
        let client = std::thread::spawn(move || {
            let Connect::Open(c) = PipeClient::connect(&n2, Duration::from_secs(5)).unwrap() else { panic!("pipe") };
            c.read_message(100)
        });
        server.accept(Some(Duration::from_secs(5))).unwrap();
        drop(server);
        assert_eq!(client.join().unwrap().unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn mutexes_are_seen() {
        assert!(!mutex_exists(&format!("Local\\LockNote_Test_None_{}", std::process::id())));
        let name = format!("Local\\LockNote_Test_Held_{}", std::process::id());
        let h = unsafe { windows::Win32::System::Threading::CreateMutexW(None, false, &HSTRING::from(name.as_str())) }.unwrap();
        assert!(mutex_exists(&name));
        drop(Owned(h));
        assert!(!mutex_exists(&name));
    }

    #[test]
    fn the_image_of_this_process_is_this_test_binary() {
        let image = process_image(std::process::id()).unwrap();
        assert_eq!(file_identity(&image).unwrap(), file_identity(&std::env::current_exe().unwrap()).unwrap());
    }
}
