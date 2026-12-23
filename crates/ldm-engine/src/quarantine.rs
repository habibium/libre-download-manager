//! The mark browsers put on downloads. Gatekeeper checks a program only if it carries this mark.

use std::io;
use std::path::Path;
use std::ptr;

use core_foundation::base::TCFType;
use core_foundation::dictionary::CFDictionary;
use core_foundation::error::CFError;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::url::{CFURL, CFURLSetResourcePropertyForKey};

const AGENT: &str = "Libre Download Manager";

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    static kCFURLQuarantinePropertiesKey: CFStringRef;
    static kLSQuarantineAgentNameKey: CFStringRef;
    static kLSQuarantineTypeKey: CFStringRef;
    static kLSQuarantineTypeWebDownload: CFStringRef;
}

/// Leaves out the link: the system would keep it, with any token in it, in a database of its own.
pub(crate) fn apply(path: &Path) -> io::Result<()> {
    let url = CFURL::from_path(path, false).ok_or(io::ErrorKind::InvalidInput)?;
    // SAFETY: constants of the system, valid as long as the process runs.
    let [property, agent, kind, web_download] = unsafe {
        [
            kCFURLQuarantinePropertiesKey,
            kLSQuarantineAgentNameKey,
            kLSQuarantineTypeKey,
            kLSQuarantineTypeWebDownload,
        ]
        .map(|constant| CFString::wrap_under_get_rule(constant))
    };
    let properties: CFDictionary<CFString, CFString> =
        CFDictionary::from_CFType_pairs(&[(agent, CFString::new(AGENT)), (kind, web_download)]);
    let mut error = ptr::null_mut();
    // SAFETY: all references are alive during the call, and `error` is ours if it gets set.
    unsafe {
        let applied = CFURLSetResourcePropertyForKey(
            url.as_concrete_TypeRef(),
            property.as_concrete_TypeRef(),
            properties.as_CFTypeRef(),
            &mut error,
        );
        if applied != 0 {
            return Ok(());
        }
        if error.is_null() {
            return Err(io::Error::other("the file could not be marked as a download"));
        }
        Err(io::Error::other(CFError::wrap_under_create_rule(error).to_string()))
    }
}
