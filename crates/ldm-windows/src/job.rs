//! Processes that end with this one.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::{io, ptr};

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};

use crate::check;

/// Ends everything in it when it is dropped, or when this process ends in whatever way.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: a handle other than null is valid and ours, and the size is that of the structure.
        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(job));
            check(SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(job)
        }
    }

    /// Children that it starts from now on belong to the job as well.
    ///
    /// # Safety
    /// `process` has to be an open handle of a process.
    pub unsafe fn take_in(&self, process: RawHandle) -> io::Result<()> {
        // SAFETY: both handles are open.
        unsafe { check(AssignProcessToJobObject(self.0.as_raw_handle(), process)) }
    }
}
