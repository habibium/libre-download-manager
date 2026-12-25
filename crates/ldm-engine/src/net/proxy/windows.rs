//! The settings under "Network & internet", as most programs see them. Scripts that choose a proxy (PAC)
//! are not supported.

use ldm_windows::registry;

use super::{Rules, of_windows};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

pub(super) fn rules() -> Rules {
    let text = |name| registry::read(KEY, name).unwrap_or_default();
    of_windows(
        registry::read_number(KEY, "ProxyEnable") == Some(1),
        &text("ProxyServer"),
        &text("ProxyOverride"),
    )
}
