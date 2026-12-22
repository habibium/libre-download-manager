use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, FOLDERID_LocalAppData, SHGetKnownFolderPath};
use windows_sys::core::GUID;

use crate::text;

/// Where the user has put it, which need not be `%USERPROFILE%\Downloads`.
pub fn downloads() -> Option<PathBuf> {
    known_folder(&FOLDERID_Downloads)
}

pub fn local_app_data() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut path = ptr::null_mut();
    // SAFETY: the function always sets `path`, which has to be freed even after a failure.
    unsafe {
        let status = SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut path);
        let folder = (status == 0).then(|| PathBuf::from(text::from_wide(path)));
        CoTaskMemFree(path.cast());
        folder.filter(|folder| folder.is_absolute())
    }
}
