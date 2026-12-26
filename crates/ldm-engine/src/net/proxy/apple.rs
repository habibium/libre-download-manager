//! The settings of the network that is in use. Scripts that choose a proxy (PAC) are not supported.

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;

use super::{Choice, Rules, choice};

#[link(name = "CFNetwork", kind = "framework")]
unsafe extern "C" {
    fn CFNetworkCopySystemProxySettings() -> CFDictionaryRef;
}

pub(super) fn rules() -> Rules {
    // SAFETY: takes nothing, and what it returns is ours.
    let settings: CFDictionary<CFString, CFType> = unsafe {
        let settings = CFNetworkCopySystemProxySettings();
        if settings.is_null() {
            return Rules::default();
        }
        CFDictionary::wrap_under_create_rule(settings)
    };
    let get = |name: &str| settings.find(CFString::new(name)).map(|value| value.clone());
    let number = |name: &str| get(name)?.downcast::<CFNumber>()?.to_i64();
    let text = |name: &str| Some(get(name)?.downcast::<CFString>()?.to_string());
    let proxy = |family: &str, scheme: &str| -> Option<Choice> {
        let host = text(&format!("{family}Proxy"))
            .filter(|host| !host.is_empty() && number(&format!("{family}Enable")) == Some(1))?;
        let host = if host.contains(':') { format!("[{host}]") } else { host };
        let port = number(&format!("{family}Port")).map(|port| format!(":{port}")).unwrap_or_default();
        Some(choice(&format!("{scheme}{host}{port}")))
    };
    let socks = proxy("SOCKS", "socks5://");
    let exceptions = get("ExceptionsList").and_then(|list| list.downcast::<CFArray>());
    let exceptions = exceptions.map(|list| {
        // SAFETY: the array holds objects of Core Foundation and lives as long as this.
        let all = list.iter().map(|entry| unsafe { CFType::wrap_under_get_rule(*entry) });
        all.filter_map(|entry| Some(entry.downcast::<CFString>()?.to_string())).collect()
    });
    Rules {
        http: proxy("HTTP", "").or_else(|| socks.clone()),
        https: proxy("HTTPS", "").or_else(|| socks.clone()),
        ftp: proxy("FTP", "").or(socks),
        bypass: exceptions.unwrap_or_default(),
    }
}
