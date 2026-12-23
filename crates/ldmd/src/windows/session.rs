use std::sync::OnceLock;
use std::time::Duration;
use std::{io, ptr, thread};

use ldm_windows::text::wide;
use tokio::signal::windows::{CtrlBreak, CtrlC, ctrl_break, ctrl_c};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW, WM_CLOSE,
    WM_ENDSESSION, WNDCLASSW,
};

/// Windows itself waits no longer than this for a program that does not answer.
const END_OF_SESSION: Duration = Duration::from_secs(5);

static REQUESTS: OnceLock<UnboundedSender<()>> = OnceLock::new();

/// Requests from the system or the user to end the process.
pub struct Termination {
    interrupt: CtrlC,
    terminate: CtrlBreak,
    session: UnboundedReceiver<()>,
}

impl Termination {
    pub fn new() -> io::Result<Self> {
        let (sender, session) = mpsc::unbounded_channel();
        let _ = REQUESTS.set(sender);
        thread::Builder::new().name("session".into()).spawn(watch_session)?;
        Ok(Self { interrupt: ctrl_c()?, terminate: ctrl_break()?, session })
    }

    pub async fn requested(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.terminate.recv() => {}
            _ = self.session.recv() => {}
        }
    }
}

/// Only programs with a window hear that the user logs off. It is never shown, but has to be
/// an ordinary one: those that exist for messages alone are left out.
fn watch_session() {
    let class = wide(ldm_windows::APP_ID.to_owned() + ".Engine");
    let title = wide("Libre Download Manager");
    // SAFETY: the strings outlive the window, which belongs to this thread.
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(handle_message),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&definition);
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        let mut message = MSG::default();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn handle_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let stop = || REQUESTS.get().map(|requests| requests.send(()));
    match message {
        WM_CLOSE => {
            stop();
            0
        }
        WM_ENDSESSION if wparam != 0 => {
            stop();
            // The system ends the process once this returns, whether or not it has finished.
            thread::sleep(END_OF_SESSION);
            0
        }
        // SAFETY: passes on what the system has passed in.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
