use std::any::Any;
use std::io;
use std::sync::mpsc::{self, Sender};
use std::thread;

use ldm_engine::types::WhenDone;
use ldm_windows::{power, registry};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

use super::{Computer, permanent_program};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The installer removes this one, too.
const NAME: &str = "Libre Download Manager";

pub struct Own;

impl Computer for Own {
    /// The wish belongs to a thread and ends with it, so it gets one of its own. The screen may go dark.
    fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>> {
        let (awake, until) = mpsc::channel::<()>();
        let (answer, answered) = mpsc::channel();
        thread::Builder::new().name("awake".into()).spawn(move || {
            // SAFETY: has no preconditions.
            let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = answer.send(before != 0);
            // Ends when the other side is gone.
            let _ = until.recv();
            // SAFETY: as above.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        })?;
        match answered.recv() {
            Ok(true) => Ok(Box::<Sender<()>>::new(awake)),
            _ => Err(io::Error::other("the system refuses to stay awake")),
        }
    }

    fn start_at_login(&self, is_wanted: bool) -> io::Result<()> {
        if !is_wanted {
            return registry::delete_value(RUN, NAME);
        }
        let command = format!("\"{}\" --detach --notify", permanent_program()?.display());
        if registry::read(RUN, NAME).as_ref() == Some(&command) {
            return Ok(());
        }
        registry::write(RUN, NAME, &command)
    }

    fn carry_out(&self, action: WhenDone) -> io::Result<()> {
        match action {
            WhenDone::Nothing => Ok(()),
            WhenDone::Sleep => power::sleep(),
            WhenDone::ShutDown => power::shut_down(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staying_awake_and_not() {
        drop(Own.keep_awake().unwrap());
    }
}
