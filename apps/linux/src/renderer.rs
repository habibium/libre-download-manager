//! Draws with cairo unless the user chose a renderer: without a GPU driver in
//! the process it needs about half the memory, and this window is simple to draw.

use std::env;
use std::sync::atomic::{AtomicBool, Ordering};

const VARIABLE: &str = "GSK_RENDERER";

static PRESET: AtomicBool = AtomicBool::new(false);

/// Call before anything else in `main`.
pub fn prefer_cairo() {
    if env::var_os(VARIABLE).is_none() {
        // SAFETY: no other thread is running yet.
        unsafe { env::set_var(VARIABLE, "cairo") };
        PRESET.store(true, Ordering::Relaxed);
    }
}

/// GTK reads the variable once, for its first window. After that it would only
/// be inherited by the apps that open the downloaded files.
pub fn forget_preference() {
    if PRESET.swap(false, Ordering::Relaxed) {
        // SAFETY: glibc removes a variable by moving pointers, which concurrent readers tolerate.
        unsafe { env::remove_var(VARIABLE) };
    }
}
