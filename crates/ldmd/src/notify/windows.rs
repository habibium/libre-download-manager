//! Notifications through the Windows Runtime. That takes five calls, which are made by hand
//! here instead of depending on bindings for all of Windows.

use std::ffi::c_void;
use std::path::Path;
use std::{env, io, ptr};

use ldm_engine::types::DownloadInfo;
use ldm_windows::{APP_ID, registry};
use url::Url;
use windows_sys::core::{GUID, HRESULT};

type HString = *mut c_void;

const RO_INIT_MULTITHREADED: i32 = 1;

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn RoInitialize(kind: i32) -> HRESULT;
    fn RoActivateInstance(class: HString, instance: *mut *mut c_void) -> HRESULT;
    fn RoGetActivationFactory(class: HString, interface: *const GUID, factory: *mut *mut c_void) -> HRESULT;
    fn WindowsCreateString(text: *const u16, length: u32, created: *mut HString) -> HRESULT;
    fn WindowsDeleteString(text: HString) -> HRESULT;
}

/// Positions in the method tables. `IUnknown` has three methods, `IInspectable` three more.
const QUERY_INTERFACE: usize = 0;
const RELEASE: usize = 2;
const FIRST_METHOD: usize = 6;

const TOAST_MANAGER: Interface = Interface(GUID::from_u128(0x50ac103f_d235_4598_bbef_98fe4d1a3ad4));
const CREATE_TOAST_NOTIFIER_WITH_ID: usize = FIRST_METHOD + 1;
const TOAST_FACTORY: Interface = Interface(GUID::from_u128(0x04124b20_82c6_4229_b109_fd9ed4662b53));
const CREATE_TOAST_NOTIFICATION: usize = FIRST_METHOD;
/// `IToastNotifier`, which the manager returns.
const SHOW: usize = FIRST_METHOD;
const XML_DOCUMENT: Interface = Interface(GUID::from_u128(0xf7f3a506_1e87_42d6_bcfb_b8c809fa5494));
const XML_DOCUMENT_IO: Interface = Interface(GUID::from_u128(0x6cd0e74e_ee65_4489_9ebf_ca43e87ba637));
const LOAD_XML: usize = FIRST_METHOD;

struct Interface(GUID);

type Create = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;

/// Blocks for a moment.
pub fn show(title: &str, download: &DownloadInfo) -> io::Result<()> {
    register()?;
    // SAFETY: the interfaces have these methods.
    unsafe {
        // Fails if somebody else has already set up this thread, which is as good.
        RoInitialize(RO_INIT_MULTITHREADED);
        let toast = toast(title, &download.filename, &download.directory)?;
        let manager = factory("Windows.UI.Notifications.ToastNotificationManager", &TOAST_MANAGER)?;
        let create = manager.method::<Create>(CREATE_TOAST_NOTIFIER_WITH_ID);
        let id = Text::new(APP_ID)?;
        let notifier = Object::from(|result| create(manager.0, id.0, result))?;

        type Show = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
        check(notifier.method::<Show>(SHOW)(notifier.0, toast.0))
    }
}

fn toast(title: &str, name: &str, folder: &Path) -> io::Result<Object> {
    let content = content(title, name, folder);
    // SAFETY: the interfaces have these methods.
    unsafe {
        let document = activate("Windows.Data.Xml.Dom.XmlDocument")?;
        let io = document.query(&XML_DOCUMENT_IO)?;
        let text = Text::new(&content)?;
        type LoadXml = unsafe extern "system" fn(*mut c_void, HString) -> HRESULT;
        check(io.method::<LoadXml>(LOAD_XML)(io.0, text.0))?;
        let document = document.query(&XML_DOCUMENT)?;
        let factory = factory("Windows.UI.Notifications.ToastNotification", &TOAST_FACTORY)?;
        let create = factory.method::<Create>(CREATE_TOAST_NOTIFICATION);
        Object::from(|result| create(factory.0, document.0, result))
    }
}

/// Without a name for the sender, Windows drops the notification.
fn register() -> io::Result<()> {
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    let icon = env::current_exe()?.with_file_name("extension").join(r"icons\icon-128.png");
    let icon = icon.is_file().then(|| icon.to_string_lossy().into_owned());
    for (name, value) in [("DisplayName", Some("Libre Download Manager".to_owned())), ("IconUri", icon)] {
        if let Some(value) = value
            && registry::read(&key, name).as_ref() != Some(&value)
        {
            registry::write(&key, name, &value)?;
        }
    }
    Ok(())
}

/// A click opens the folder, not the file, which could be a program.
fn content(title: &str, name: &str, folder: &Path) -> String {
    let folder = Url::from_directory_path(folder).map(String::from);
    let action = folder.map_or_else(
        |()| String::new(),
        |folder| format!(r#" activationType="protocol" launch="{}""#, escape(&folder)),
    );
    format!(
        r#"<toast{action}><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escape(title),
        escape(name),
    )
}

fn escape(text: &str) -> String {
    text.chars()
        // Not allowed in XML in any form.
        .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .fold(String::new(), |mut escaped, c| {
            match c {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' => escaped.push_str("&quot;"),
                c => escaped.push(c),
            }
            escaped
        })
}

fn check(result: HRESULT) -> io::Result<()> {
    if result < 0 { Err(io::Error::other(format!("error 0x{result:08x}"))) } else { Ok(()) }
}

struct Text(HString);

impl Text {
    fn new(text: &str) -> io::Result<Self> {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut created = ptr::null_mut();
        // SAFETY: copies the text.
        check(unsafe { WindowsCreateString(text.as_ptr(), text.len() as u32, &mut created) })?;
        Ok(Self(created))
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        // SAFETY: created by `new`.
        unsafe { WindowsDeleteString(self.0) };
    }
}

/// A counted reference to a COM object, seen through one of its interfaces.
struct Object(*mut c_void);

impl Object {
    fn from(create: impl FnOnce(*mut *mut c_void) -> HRESULT) -> io::Result<Self> {
        let mut created = ptr::null_mut();
        check(create(&mut created))?;
        if created.is_null() { Err(io::ErrorKind::NotFound.into()) } else { Ok(Self(created)) }
    }

    /// # Safety
    ///
    /// `F` has to be the type of the method in this place.
    unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: an object starts with a pointer to its method table.
        unsafe { (*self.0.cast::<*const F>()).add(index).read() }
    }

    fn query(&self, interface: &Interface) -> io::Result<Self> {
        type QueryInterface =
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
        // SAFETY: every object has this method.
        unsafe {
            let query = self.method::<QueryInterface>(QUERY_INTERFACE);
            Self::from(|result| query(self.0, &interface.0, result))
        }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        // SAFETY: every object has this method, and this reference is ours.
        unsafe { self.method::<Release>(RELEASE)(self.0) };
    }
}

fn activate(class: &str) -> io::Result<Object> {
    let class = Text::new(class)?;
    // SAFETY: the name outlives the call.
    Object::from(|result| unsafe { RoActivateInstance(class.0, result) })
}

fn factory(class: &str, interface: &Interface) -> io::Result<Object> {
    let class = Text::new(class)?;
    // SAFETY: the name outlives the call.
    Object::from(|result| unsafe { RoGetActivationFactory(class.0, &interface.0, result) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_change_the_notification() {
        assert_eq!(escape("a\u{1}<b> & \"c\""), "a&lt;b&gt; &amp; &quot;c&quot;");
    }

    /// The same kinds of calls, but on classes that Wine has as well.
    #[test]
    fn calls_reach_the_windows_runtime() {
        const VALUES: Interface = Interface(GUID::from_u128(0x629bdbc8_d932_4ff4_96b9_8d96c5c1e858));
        const CREATE_STRING: usize = FIRST_METHOD + 12;
        const VALUE: Interface = Interface(GUID::from_u128(0x4bd682dd_7554_40e9_9a9b_82654ede7e62));
        const GET_STRING: usize = FIRST_METHOD + 13;
        type CreateString = unsafe extern "system" fn(*mut c_void, HString, *mut *mut c_void) -> HRESULT;
        type GetString = unsafe extern "system" fn(*mut c_void, *mut HString) -> HRESULT;
        #[link(name = "combase", kind = "raw-dylib")]
        unsafe extern "system" {
            fn WindowsGetStringRawBuffer(text: HString, length: *mut u32) -> *const u16;
        }

        // SAFETY: the interfaces have these methods.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED);
            let values = factory("Windows.Foundation.PropertyValue", &VALUES).unwrap();
            let text = Text::new("ä 日本").unwrap();
            let create = values.method::<CreateString>(CREATE_STRING);
            let value = Object::from(|result| create(values.0, text.0, result)).unwrap();
            let value = value.query(&VALUE).unwrap();
            assert!(value.query(&TOAST_MANAGER).is_err());
            let mut returned = Text(ptr::null_mut());
            check(value.method::<GetString>(GET_STRING)(value.0, &mut returned.0)).unwrap();
            let returned = WindowsGetStringRawBuffer(returned.0, ptr::null_mut());
            assert_eq!(ldm_windows::text::from_wide(returned), "ä 日本");
        }
    }

    #[test]
    fn the_system_understands_the_content() {
        if ldm_windows::is_wine() {
            return;
        }
        // SAFETY: has no preconditions.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let folder = env::temp_dir();
        toast("Download <finished>", "a & \"b\".zip", &folder).unwrap();
        factory("Windows.UI.Notifications.ToastNotificationManager", &TOAST_MANAGER).unwrap();
    }
}
