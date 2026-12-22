//! Keeps other users away from what belongs to the current one.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorDacl,
    GetTokenInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SetKernelObjectSecurity, TOKEN_QUERY, TOKEN_USER,
    TokenUser, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::check;
use crate::text::{from_wide, wide, wide_path};

/// Frees what the system has allocated with `LocalAlloc`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: nothing else frees it.
        unsafe { LocalFree(self.0) };
    }
}

/// The user this process runs as.
struct User(Vec<u64>);

impl User {
    fn current() -> io::Result<Self> {
        // SAFETY: the buffer is as large as the system asks for, and aligned for its pointers.
        unsafe {
            let mut token = ptr::null_mut();
            check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token))?;
            let token = OwnedHandle::from_raw_handle(token);
            let mut length = 0;
            GetTokenInformation(token.as_raw_handle(), TokenUser, ptr::null_mut(), 0, &mut length);
            let mut buffer = vec![0_u64; (length as usize).div_ceil(8)];
            let information = buffer.as_mut_ptr().cast();
            check(GetTokenInformation(token.as_raw_handle(), TokenUser, information, length, &mut length))?;
            Ok(Self(buffer))
        }
    }

    fn sid(&self) -> PSID {
        // SAFETY: `current` has filled the buffer with this structure.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_text(&self) -> io::Result<String> {
        let mut text = ptr::null_mut();
        // SAFETY: the function allocates the text, which ends with a zero.
        unsafe {
            check(ConvertSidToStringSidW(self.sid(), &mut text))?;
            let text = Local(text.cast());
            Ok(from_wide(text.0.cast()).to_string_lossy().into_owned())
        }
    }
}

/// Such as `S-1-5-21-1004336348-1177238915-682003330-1001`.
pub fn current_user() -> io::Result<String> {
    User::current()?.sid_text()
}

/// Who may use an object. The owner is always the current user, also in an elevated process,
/// where it would otherwise be the administrators.
pub struct Access(Local);

impl Access {
    pub fn current_user_only() -> io::Result<Self> {
        let user = current_user()?;
        Self::parse(&format!("O:{user}D:P(A;;GA;;;{user})"))
    }

    pub fn nobody() -> io::Result<Self> {
        Self::parse(&format!("O:{}D:P", current_user()?))
    }

    /// Whatever is created in the directory inherits it.
    fn directory() -> io::Result<Self> {
        let user = current_user()?;
        Self::parse(&format!("O:{user}D:P(A;OICI;FA;;;{user})"))
    }

    fn parse(sddl: &str) -> io::Result<Self> {
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: the function allocates the descriptor.
        unsafe {
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            ))?;
        }
        Ok(Self(Local(descriptor)))
    }

    /// Borrows from `self` without saying so: `self` has to live longer.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: 0,
        }
    }

    /// Replaces the access rights, but not the owner. The handle needs `WRITE_DAC`.
    pub fn apply(&self, object: &impl AsRawHandle) -> io::Result<()> {
        // SAFETY: both arguments are valid for as long as they are borrowed.
        unsafe { check(SetKernelObjectSecurity(object.as_raw_handle(), DACL_SECURITY_INFORMATION, self.0.0)) }
    }

    fn rules(&self) -> io::Result<*const ACL> {
        let (mut present, mut rules, mut defaulted) = (0, ptr::null_mut(), 0);
        // SAFETY: the descriptor is valid, and the list stays a part of it.
        unsafe { check(GetSecurityDescriptorDacl(self.0.0, &mut present, &mut rules, &mut defaulted))? };
        Ok(rules)
    }
}

/// Whether the object behind the handle, such as a pipe, belongs to the current user.
pub fn is_own(object: &impl AsRawHandle) -> io::Result<bool> {
    let user = User::current()?;
    let (mut owner, mut descriptor) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: `owner` points into the descriptor, which lives until the end of the function.
    unsafe {
        let status = GetSecurityInfo(
            object.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        );
        check_status(status)?;
        let _descriptor = Local(descriptor);
        Ok(!owner.is_null() && EqualSid(owner, user.sid()) != 0)
    }
}

/// Whether nobody but the current user has any rights to the object. For tests.
///
/// Leaves out the system itself, which can get at everything anyway.
pub fn is_private(object: &impl AsRawHandle) -> io::Result<bool> {
    let user = User::current()?;
    let (mut rules, mut descriptor) = (ptr::null_mut::<ACL>(), ptr::null_mut());
    // SAFETY: the rules are a part of the descriptor, which lives until the end of the function.
    unsafe {
        let status = GetSecurityInfo(
            object.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut rules,
            ptr::null_mut(),
            &mut descriptor,
        );
        check_status(status)?;
        let _descriptor = Local(descriptor);
        // Without a list, everybody has all rights.
        if rules.is_null() {
            return Ok(false);
        }
        for index in 0..(*rules).AceCount {
            let mut rule = ptr::null_mut();
            check(GetAce(rules, index.into(), &mut rule))?;
            let who = (&raw mut (*rule.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast();
            if EqualSid(who, user.sid()) == 0 && IsWellKnownSid(who, WinLocalSystemSid) == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn check_status(status: u32) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(status as i32)) }
}

/// Creates `dir` accessible to the current user only, tightening it if it exists.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let access = Access::directory()?;
    let path = wide_path(dir)?;
    // SAFETY: the path ends with a zero, and `access` outlives the calls.
    unsafe {
        let Err(error) = check(CreateDirectoryW(path.as_ptr(), &access.attributes())) else {
            return Ok(());
        };
        if error.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) || !dir.is_dir() {
            return Err(error);
        }
        check_status(SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            access.rules()?,
            ptr::null(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;

    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    use super::*;

    fn open(path: &Path) -> File {
        OpenOptions::new().read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).unwrap()
    }

    #[test]
    fn private_directories() {
        assert!(current_user().unwrap().starts_with("S-1-5-"));
        let temp = tempfile::tempdir().unwrap();
        let new = temp.path().join("a/b");
        create_private_dir(&new).unwrap();
        assert!(is_private(&open(&new)).unwrap());
        assert!(is_own(&open(&new)).unwrap());
        fs::write(new.join("file"), "x").unwrap();
        assert!(crate::is_wine() || is_private(&open(&new.join("file"))).unwrap());

        // From an earlier version or created by hand.
        let old = temp.path().join("old");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("file"), "x").unwrap();
        create_private_dir(&old).unwrap();
        assert!(crate::is_wine() || is_private(&open(&old)).unwrap());
        assert!(crate::is_wine() || is_private(&open(&old.join("file"))).unwrap());
        assert_eq!(fs::read(old.join("file")).unwrap(), b"x");

        assert!(create_private_dir(&old.join("file")).is_err());
    }
}
