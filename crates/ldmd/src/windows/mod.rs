mod session;
pub mod toast;

use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{env, future, ptr};

use ldm_ipc::{Paths, transport};
use ldm_windows::folders;
use ldm_windows::process::system_root;
use ldm_windows::security::{Access, create_private_dir};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::Notify;
use tokio::time::{Instant, sleep};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_BUSY};
use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

pub use session::Termination;

pub type Reader = ReadHalf<NamedPipeServer>;
pub type Writer = WriteHalf<NamedPipeServer>;

/// An engine that is just shutting down keeps the name until its last client has gone.
const NAME_TIMEOUT: Duration = Duration::from_secs(3);

/// Before the options are read, because their mistakes are reported there. A detached engine
/// must not have the console of its caller, whose Ctrl+C would end it as well.
pub fn find_console() {
    if env::args_os().all(|argument| argument != "--detach") {
        ldm_windows::console::attach_to_parent();
    }
}

pub fn prepare(detach: bool, paths: &Paths) -> io::Result<()> {
    if detach {
        // Whoever started this process cannot pass on a file for the messages without passing
        // on everything else.
        create_private_dir(&paths.state_dir)?;
        fs::write(paths.log_file(), "")?;
        let log = OpenOptions::new().append(true).open(paths.log_file())?;
        // SAFETY: the handle stays open until the process ends.
        unsafe { SetStdHandle(STD_ERROR_HANDLE, log.into_raw_handle()) };
        // A folder that is in use cannot be deleted, nor its drive removed.
        env::set_current_dir(system_root())?;
    }
    transport::check_address(&paths.socket)
}

pub struct Listener {
    address: PathBuf,
    door: Door,
    access: Access,
}

// SAFETY: a security descriptor that nobody changes.
unsafe impl Send for Listener {}

/// Where new clients come in.
#[derive(Clone)]
pub struct Door(Arc<Hinge>);

struct Hinge {
    /// The instance of the pipe that waits for the next client. There always is one while the
    /// door is open, so nobody else can take the name.
    next: Mutex<Option<Arc<NamedPipeServer>>>,
    is_open: AtomicBool,
    closed: Notify,
}

impl Door {
    /// Clients that have connected before can still be accepted.
    pub fn close(&self) {
        self.0.is_open.store(false, Ordering::Release);
        let mut next = self.next();
        // Applies to every instance, and thus to everybody who tries from now on.
        if let Some(pipe) = &*next
            && let Err(error) = Access::nobody().and_then(|access| access.apply(&**pipe))
        {
            eprintln!("cannot turn new clients away: {error}");
        }
        // Wine opens a pipe regardless of its access rights, but not without this instance.
        next.take_if(|pipe| !has_client(pipe));
        self.0.closed.notify_waiters();
    }

    fn is_open(&self) -> bool {
        self.0.is_open.load(Ordering::Acquire)
    }

    fn next(&self) -> MutexGuard<'_, Option<Arc<NamedPipeServer>>> {
        self.0.next.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn has_client(pipe: &NamedPipeServer) -> bool {
    let nothing = ptr::null_mut();
    // SAFETY: asks for nothing but whether there is anybody to read from.
    unsafe {
        PeekNamedPipe(pipe.as_raw_handle(), nothing, 0, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
            != 0
    }
}

fn create(address: &Path, access: &Access, is_first: bool) -> io::Result<NamedPipeServer> {
    let mut attributes = access.attributes();
    let mut options = ServerOptions::new();
    options.first_pipe_instance(is_first).write_dac(true).reject_remote_clients(true);
    // SAFETY: the attributes and what they refer to outlive the call.
    unsafe { options.create_with_security_attributes_raw(address, (&raw mut attributes).cast()) }
}

impl Listener {
    pub async fn bind(address: &Path) -> io::Result<Self> {
        let access = Access::current_user_only()?;
        let deadline = Instant::now() + NAME_TIMEOUT;
        let first = loop {
            match create(address, &access, true) {
                Err(error) if is_taken(&error) && Instant::now() < deadline => {
                    sleep(Duration::from_millis(20)).await;
                }
                Err(error) if is_taken(&error) => {
                    let message = format!("another program uses the pipe {}", address.display());
                    return Err(io::Error::new(io::ErrorKind::AddrInUse, message));
                }
                first => break first?,
            }
        };
        let door = Door(Arc::new(Hinge {
            next: Mutex::new(Some(Arc::new(first))),
            is_open: AtomicBool::new(true),
            closed: Notify::new(),
        }));
        Ok(Self { address: address.to_owned(), door, access })
    }

    pub fn door(&self) -> &Door {
        &self.door
    }

    /// Nobody can delete a pipe.
    pub fn restore(&mut self) -> io::Result<()> {
        Ok(())
    }

    /// Closes the door, unless somebody has come in at the very last moment.
    pub async fn leave(&mut self) -> io::Result<Option<(Reader, Writer)>> {
        self.door.close();
        let late = self.door.next().take().and_then(Arc::into_inner);
        let Some(pipe) = late else { return Ok(None) };
        if pipe.connect().await.is_err() {
            return Ok(None);
        }
        self.access.apply(&pipe)?;
        self.door.0.is_open.store(true, Ordering::Release);
        self.next_instance()?;
        Ok(Some(tokio::io::split(pipe)))
    }

    fn next_instance(&self) -> io::Result<Arc<NamedPipeServer>> {
        let mut next = self.door.next();
        match &*next {
            Some(pipe) => Ok(pipe.clone()),
            None => {
                let pipe = create(&self.address, &self.access, false)?;
                Ok(next.insert(Arc::new(pipe)).clone())
            }
        }
    }

    pub async fn accept(&mut self) -> io::Result<(Reader, Writer)> {
        loop {
            let closed = self.door.0.closed.notified();
            if self.door.next().is_none() && !self.door.is_open() {
                future::pending::<()>().await;
            }
            let pipe = self.next_instance()?;
            let connected = tokio::select! {
                connected = pipe.connect() => connected,
                () = closed => continue,
            };
            self.door.next().take();
            match connected {
                Ok(()) => {
                    if self.door.is_open() {
                        // As soon as possible, because others may already be waiting.
                        self.next_instance()?;
                    }
                    if let Some(pipe) = Arc::into_inner(pipe) {
                        return Ok(tokio::io::split(pipe));
                    }
                }
                // This client has already gone again.
                Err(error) if error.raw_os_error() == Some(ERROR_NO_DATA as i32) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

fn is_taken(error: &io::Error) -> bool {
    [ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY].iter().any(|&code| error.raw_os_error() == Some(code as i32))
}

pub fn default_download_dir() -> PathBuf {
    folders::downloads().unwrap_or_else(|| {
        env::var_os("USERPROFILE").map_or_else(|| PathBuf::from(r"C:\"), PathBuf::from).join("Downloads")
    })
}
