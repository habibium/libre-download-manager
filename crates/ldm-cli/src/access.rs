//! `ldm login` and `ldm proxy`: whatever stands between this computer and a server.

use std::io::Write;

use ldm_ipc::protocol::*;
use ldm_ipc::types::{Login, ProxyMode, ProxySettings, Settings, SettingsPatch};

use crate::add::first_line;
use crate::args::Text;
use crate::output::{clean, fit, width};
use crate::settings::{self, Key};
use crate::{Error, advice, connect, print_json, secret};

pub fn list_logins(json: bool, out: &mut impl Write) -> Result<(), Error> {
    let logins = connect()?.call::<ListLogins>(Empty {})?;
    if json {
        return Ok(print_json(out, &logins)?);
    }
    if logins.is_empty() {
        writeln!(out, "No logins. 'ldm login <host>' saves one.")?;
        return Ok(());
    }
    let hosts: Vec<String> = logins.iter().map(|login| clean(&login.host)).collect();
    let host_width = hosts.iter().map(|host| width(host)).max().unwrap_or(0).max(6);
    writeln!(out, "{}  NAME", fit("SERVER", host_width))?;
    for (login, host) in logins.iter().zip(&hosts) {
        writeln!(out, "{}  {}", fit(host, host_width), clean(&login.username))?;
    }
    Ok(())
}

pub fn save_login(
    host: String,
    user: Option<String>,
    password: Option<Text>,
    out: &mut impl Write,
) -> Result<(), Error> {
    let nobody = || {
        let message = "there is nobody to ask. Use --user, and --password-file for the password";
        Error::Usage(message.into())
    };
    let username = match user {
        Some(user) => user,
        None if secret::can_ask() => secret::ask(&format!("Name for {}: ", clean(&host)))?,
        None => return Err(nobody()),
    };
    if username.is_empty() {
        return Err(Error::Failed("nothing was saved, because there is no name".into()));
    }
    let password = match &password {
        Some(password) => first_line(password)?,
        None if secret::can_ask() => secret::ask_password("Password: ")?,
        None => return Err(nobody()),
    };
    let before = connect()?.call::<ListLogins>(Empty {})?;
    let logins = connect()?.call::<SetLogin>(LoginParams { host: host.clone(), username, password })?;
    // The engine keeps the host and port of a whole address.
    let saved = logins.iter().find(|login| !before.contains(login));
    // None of them is new if only the password is another one.
    let name = saved.map_or(advice::host(&host), |login: &Login| login.host.as_str());
    writeln!(out, "Saved the login for {}.", clean(name))?;
    Ok(())
}

pub fn remove_login(host: String, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    let before = client.call::<ListLogins>(Empty {})?.len();
    let after = client.call::<RemoveLogin>(Host { host: host.clone() })?.len();
    if after == before {
        return Err(Error::Failed(format!("there is no login for {}. 'ldm login' lists them", clean(&host))));
    }
    writeln!(out, "Deleted the login for {}.", clean(&host))?;
    Ok(())
}

pub fn show_proxy(json: bool, out: &mut impl Write) -> Result<(), Error> {
    let settings = connect()?.call::<GetSettings>(Empty {})?;
    if json {
        return Ok(print_json(out, &settings::to_json(&settings)["proxy"])?);
    }
    print_proxy(&settings, out)
}

fn print_proxy(settings: &Settings, out: &mut impl Write) -> Result<(), Error> {
    let except = Key::NoProxy.text(settings);
    match settings.proxy.mode {
        ProxyMode::None => writeln!(out, "Without a proxy.")?,
        ProxyMode::System => {
            writeln!(out, "The proxy that the system or the environment names, if there is one.")?
        }
        ProxyMode::Manual => writeln!(out, "{}", Key::Proxy.text(settings))?,
    }
    if settings.proxy.mode != ProxyMode::None && !settings.proxy.bypass.is_empty() {
        writeln!(out, "Reached without it: {except}")?;
    }
    Ok(())
}

pub fn change_proxy(value: Option<Text>, except: Option<String>, out: &mut impl Write) -> Result<(), Error> {
    let current = connect()?.call::<GetSettings>(Empty {})?;
    let mut proxy = current.proxy.clone();
    if let Some(value) = value {
        let mut address = first_line(&value)?.trim().to_owned();
        if let Some(at) = secret::lacks_password(&address).filter(|_| secret::can_ask()) {
            let password = secret::ask_password("Password for the proxy: ")?;
            if !password.is_empty() {
                address.insert_str(at, &format!(":{}", secret::escape(&password)));
            }
        }
        let patch = Key::Proxy.patch(&address, &current).map_err(Error::Usage)?;
        let ProxySettings { mode, url, .. } = patch.proxy.unwrap_or_default();
        (proxy.mode, proxy.url) = (mode, url);
    }
    if let Some(except) = except {
        proxy.bypass = settings::bypass(&except);
    }
    let patch = SettingsPatch { proxy: Some(proxy), ..SettingsPatch::default() };
    print_proxy(&connect()?.call::<UpdateSettings>(patch)?, out)
}
