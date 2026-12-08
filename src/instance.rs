//! One Undavi at a time. The first one started listens for others: on a named pipe on
//! Windows, a socket in the user's runtime folder elsewhere, named for the settings
//! folder (so one with other settings, a test's say, is another). Starting Undavi again
//! hands the one that's running what it was started with (preset and group files to
//! add, or nothing), and quits; that one comes to the front.

use iced::futures::channel::mpsc;
use iced::futures::stream::{self, BoxStream, StreamExt};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// What an update starts the new Undavi with: it waits for the old one to close, rather
/// than handing over to it.
pub const REPLACING: &str = "--replacing";

/// How long a new Undavi waits for the one it replaces.
const REPLACE_WAIT: Duration = Duration::from_secs(10);

/// What a message starts with; anything else is left alone.
const MAGIC: &[u8] = b"undavi 1\n";

/// The most that's read of one.
const MAX_MESSAGE: u64 = 64 << 10;

/// What another start of Undavi asked for: files to add (none: only to come to the
/// front).
pub type Request = Vec<PathBuf>;

/// Where the one that's running listens: a named pipe (Windows) or a socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel(PathBuf);

/// FNV-1a: the same in every version of Undavi, so an update finds the one it replaces.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Channel {
    /// The one for the settings folder `dir`. `None` where there's no telling (no
    /// folder for a socket, or a platform without either).
    pub fn for_settings(dir: Option<&Path>) -> Option<Self> {
        let key = dir.map_or_else(String::new, |d| d.to_string_lossy().into_owned());
        // (One folder, whatever the case, where names don't tell cases apart.)
        let key = if cfg!(windows) {
            key.to_lowercase()
        } else {
            key
        };
        let name = format!("undavi-{:016x}", fnv(key.as_bytes()));
        if cfg!(windows) {
            return Some(Self(PathBuf::from(format!(r"\\.\pipe\{name}"))));
        }
        if !cfg!(unix) {
            return None;
        }
        // The user's runtime folder (only theirs), or the settings folder without one.
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from);
        Some(Self(
            runtime
                .or(dir.map(Path::to_path_buf))?
                .join(format!("{name}.sock")),
        ))
    }
}

/// The files on a command line (as full paths), but not the options.
pub fn files_in(args: impl IntoIterator<Item = OsString>) -> Vec<PathBuf> {
    args.into_iter()
        .filter(|a| !a.to_string_lossy().starts_with("--"))
        .map(|a| std::path::absolute(&a).unwrap_or_else(|_| PathBuf::from(a)))
        .collect()
}

/// A request, the way it's sent: [`MAGIC`], then each file after a NUL (which no path
/// has).
fn encode(files: &[PathBuf]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for f in files {
        out.push(0);
        #[cfg(unix)]
        out.extend(std::os::unix::ffi::OsStrExt::as_bytes(f.as_os_str()));
        #[cfg(not(unix))]
        out.extend(f.to_string_lossy().as_bytes());
    }
    out
}

/// What a message asks for, if it's a request.
fn decode(message: &[u8]) -> Option<Request> {
    let rest = message.strip_prefix(MAGIC)?;
    let files = rest.split(|&b| b == 0).filter(|f| !f.is_empty());
    #[cfg(unix)]
    let files = files
        .map(|f| PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(f)));
    #[cfg(not(unix))]
    let files = files.map(|f| PathBuf::from(String::from_utf8_lossy(f).into_owned()));
    Some(files.collect())
}

/// Whether this is the Undavi that runs.
pub enum Claim {
    /// It is: other starts come through this.
    First(Listener),
    /// Another one is, and has what this one was started with: this one quits.
    Handed,
    /// There's no telling: it runs anyway.
    Alone,
}

/// Become the Undavi listening on `channel`, or hand `files` to the one that is. One
/// started `replacing` another waits for that one to close first.
pub fn claim(channel: Option<&Channel>, files: &[PathBuf], replacing: bool) -> Claim {
    let Some(channel) = channel else {
        return Claim::Alone;
    };
    let until = Instant::now()
        + if replacing {
            REPLACE_WAIT
        } else {
            Duration::ZERO
        };
    // (The other one may close between the two steps: then it's tried again.)
    for _ in 0..1000 {
        match system::listen(&channel.0) {
            Ok(Some(listener)) => return Claim::First(listener),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => match system::send(&channel.0, &encode(files)) {
                Ok(()) => return Claim::Handed,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    eprintln!("undavi: couldn't reach the Undavi that's running: {e}");
                    return Claim::Alone;
                }
            },
            Err(e) => {
                eprintln!("undavi: couldn't tell whether Undavi is running already: {e}");
                return Claim::Alone;
            }
        }
    }
    Claim::Alone
}

pub use system::Listener;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What other starts ask for, for [`requests`].
static INBOX: Mutex<Option<mpsc::UnboundedReceiver<Request>>> = Mutex::new(None);
/// The files this one was started with, for [`opened_with`].
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Listen for other starts, on a thread of its own, until Undavi quits.
pub fn listen(listener: Listener) {
    let (tx, rx) = mpsc::unbounded();
    *lock(&INBOX) = Some(rx);
    let serve = move || {
        let mut failed = 0;
        while failed < 10 {
            match listener.next() {
                Ok(message) => {
                    failed = 0;
                    if let Some(request) = decode(&message)
                        && tx.unbounded_send(request).is_err()
                    {
                        // Nobody's reading: Undavi is closing.
                        return;
                    }
                }
                Err(e) => {
                    eprintln!("undavi: couldn't hear from another start of Undavi: {e}");
                    failed += 1;
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("undavi-instance".into())
        .spawn(serve)
    {
        eprintln!("undavi: couldn't listen for other starts of Undavi: {e}");
    }
}

/// What other starts of Undavi ask for (once: a second stream never ends empty).
pub fn requests() -> BoxStream<'static, Request> {
    match lock(&INBOX).take() {
        Some(rx) => rx.boxed(),
        None => stream::pending().boxed(),
    }
}

/// Keep the files Undavi was started with, for the app to add.
pub fn opened(files: Vec<PathBuf>) {
    *lock(&OPENED) = files;
}

/// The files Undavi was started with (once).
pub fn opened_with() -> Vec<PathBuf> {
    std::mem::take(&mut *lock(&OPENED))
}

#[cfg(windows)]
mod system {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    use windows::core::HSTRING;

    /// The pipe, which only this user's programs on this computer can write to.
    pub struct Listener(File);

    fn is(e: &io::Error, code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
        e.raw_os_error() == Some(code.0 as i32)
    }

    /// Listen at `pipe`, unless another Undavi does (`None`).
    pub fn listen(pipe: &Path) -> io::Result<Option<Listener>> {
        // SAFETY: the name outlives the call, and the handle it returns is the File's.
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(pipe.as_os_str()),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                64 << 10,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            let e = io::Error::last_os_error();
            let taken = is(&e, ERROR_ACCESS_DENIED) || is(&e, ERROR_PIPE_BUSY);
            return if taken { Ok(None) } else { Err(e) };
        }
        // SAFETY: a pipe just made, and nothing else's.
        Ok(Some(Listener(unsafe { File::from_raw_handle(handle.0) })))
    }

    /// Send `message` to the Undavi listening at `pipe`, and let it come to the front
    /// (Windows only lets the program the user just started say so).
    pub fn send(pipe: &Path, message: &[u8]) -> io::Result<()> {
        for _ in 0..10 {
            match std::fs::OpenOptions::new().write(true).open(pipe) {
                Ok(mut file) => {
                    let mut pid = 0;
                    // SAFETY: the handle is the open pipe's.
                    let server = unsafe {
                        GetNamedPipeServerProcessId(HANDLE(file.as_raw_handle()), &mut pid)
                    };
                    if server.is_ok() {
                        // SAFETY: a plain call.
                        let _ = unsafe { AllowSetForegroundWindow(pid) };
                    }
                    return file.write_all(message);
                }
                // Busy with another start: wait for it.
                Err(e) if is(&e, ERROR_PIPE_BUSY) => {
                    // SAFETY: the name outlives the call.
                    let _ = unsafe { WaitNamedPipeW(&HSTRING::from(pipe.as_os_str()), 1000) };
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "it's busy"))
    }

    impl Listener {
        /// The next message: everything one start sends.
        pub fn next(&self) -> io::Result<Vec<u8>> {
            let handle = HANDLE(self.0.as_raw_handle());
            // SAFETY: the pipe is open for as long as `self`.
            match unsafe { ConnectNamedPipe(handle, None) } {
                Ok(()) => {}
                // It connected before we asked, or even wrote and closed already: what
                // it wrote is there to read.
                Err(e)
                    if e.code() == ERROR_PIPE_CONNECTED.to_hresult()
                        || e.code() == ERROR_NO_DATA.to_hresult() => {}
                Err(e) => return Err(e.into()),
            }
            let mut message = Vec::new();
            let read = (&self.0).take(super::MAX_MESSAGE).read_to_end(&mut message);
            // SAFETY: as above.
            let _ = unsafe { DisconnectNamedPipe(handle) };
            match read {
                // (A closed pipe is the end of the message.)
                Err(e) if !is(&e, ERROR_BROKEN_PIPE) => Err(e),
                _ => Ok(message),
            }
        }
    }
}

#[cfg(unix)]
mod system {
    use std::io::{self, Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::Duration;

    /// The socket (in a folder only this user can get into).
    pub struct Listener(UnixListener);

    /// Listen at `socket`, unless another Undavi does (`None`).
    pub fn listen(socket: &Path) -> io::Result<Option<Listener>> {
        if let Some(dir) = socket.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match UnixListener::bind(socket) {
            Ok(l) => Ok(Some(Listener(l))),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                // Someone's listening (an empty message is nothing to them), or it's
                // left from one that didn't close.
                if UnixStream::connect(socket).is_ok() {
                    return Ok(None);
                }
                std::fs::remove_file(socket)?;
                UnixListener::bind(socket).map(|l| Some(Listener(l)))
            }
            Err(e) => Err(e),
        }
    }

    /// Send `message` to the Undavi listening at `socket`.
    pub fn send(socket: &Path, message: &[u8]) -> io::Result<()> {
        UnixStream::connect(socket)?.write_all(message)
    }

    impl Listener {
        /// The next message: everything one start sends.
        pub fn next(&self) -> io::Result<Vec<u8>> {
            let (stream, _) = self.0.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut message = Vec::new();
            (&stream)
                .take(super::MAX_MESSAGE)
                .read_to_end(&mut message)?;
            Ok(message)
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod system {
    use std::io;
    use std::path::Path;

    /// Never made: there's no telling here.
    pub struct Listener;

    pub fn listen(_: &Path) -> io::Result<Option<Listener>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn send(_: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    impl Listener {
        pub fn next(&self) -> io::Result<Vec<u8>> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel of the test's own, never the user's Undavi's.
    fn scratch(name: &str) -> Channel {
        let name = format!("undavi-test-{name}-{}", std::process::id());
        if cfg!(windows) {
            Channel(PathBuf::from(format!(r"\\.\pipe\{name}")))
        } else {
            Channel(std::env::temp_dir().join(format!("{name}.sock")))
        }
    }

    #[test]
    fn requests_go_and_come_back_the_same() {
        let files = vec![
            PathBuf::from("/a/Mocha.usp"),
            PathBuf::from("/b c/Evening.ugp"),
        ];
        assert_eq!(decode(&encode(&files)), Some(files));
        assert_eq!(decode(&encode(&[])), Some(Vec::new()));
        assert_eq!(decode(b""), None, "a look to see whether it's there");
        assert_eq!(decode(b"GET / HTTP/1.1"), None);
    }

    #[test]
    fn channels_are_named_for_the_settings_folder() {
        let a = Channel::for_settings(Some(Path::new("/home/a/.config/undavi")));
        let b = Channel::for_settings(Some(Path::new("/home/b/.config/undavi")));
        assert_ne!(a, b);
        assert_eq!(
            a,
            Channel::for_settings(Some(Path::new("/home/a/.config/undavi")))
        );
        // The same in every version.
        assert_eq!(fnv(b"undavi"), 0x1f2d_80eb_2f8d_68b4);
    }

    #[test]
    fn options_are_not_files() {
        let args = ["--replacing", "Mocha.usp"].map(OsString::from);
        let files = files_in(args);
        assert_eq!(files.len(), 1);
        assert!(files[0].is_absolute() && files[0].ends_with("Mocha.usp"));
    }

    /// The next request (a look to see whether it's there isn't one).
    fn next_request(listener: &Listener) -> Request {
        loop {
            if let Some(request) = decode(&listener.next().unwrap()) {
                return request;
            }
        }
    }

    fn clean(channel: &Channel) {
        if cfg!(unix) {
            let _ = std::fs::remove_file(&channel.0);
        }
    }

    #[test]
    fn a_second_start_hands_its_files_to_the_first() {
        let channel = scratch("hand");
        clean(&channel);
        let Claim::First(first) = claim(Some(&channel), &[], false) else {
            panic!("the first one runs");
        };
        let files = vec![PathBuf::from("/x/Mocha.usp")];
        // One that's sent and gone before the first one even listens is still heard.
        let reading = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            (next_request(&first), first)
        });
        assert!(matches!(
            claim(Some(&channel), &files, false),
            Claim::Handed
        ));
        let (request, first) = reading.join().unwrap();
        assert_eq!(request, files);
        // And one while it listens.
        let reading = std::thread::spawn(move || (next_request(&first), first));
        assert!(matches!(
            claim(Some(&channel), &files, false),
            Claim::Handed
        ));
        let (request, first) = reading.join().unwrap();
        assert_eq!(request, files);
        // A plain start: just come to the front.
        let reading = std::thread::spawn(move || next_request(&first));
        assert!(matches!(claim(Some(&channel), &[], false), Claim::Handed));
        assert_eq!(reading.join().unwrap(), Vec::<PathBuf>::new());
        // Once it's closed, the next one runs.
        assert!(matches!(claim(Some(&channel), &[], false), Claim::First(_)));
        clean(&channel);
    }

    #[test]
    fn one_that_replaces_another_waits_for_it_to_close() {
        let channel = scratch("replace");
        clean(&channel);
        let Claim::First(old) = claim(Some(&channel), &[], false) else {
            panic!("the first one runs");
        };
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(old);
        });
        assert!(matches!(claim(Some(&channel), &[], true), Claim::First(_)));
        closing.join().unwrap();
        assert!(matches!(claim(None, &[], false), Claim::Alone));
        clean(&channel);
    }
}
