mod add_dialog;
mod application;
mod chart;
mod engine;
mod folder;
mod links;
mod model;
mod preferences;
mod preferred_width;
mod renderer;
mod row;
mod speed;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

fn main() -> glib::ExitCode {
    renderer::prefer_cairo();
    let resources = gio::Resource::from_data(&glib::Bytes::from_static(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/resources.gresource"
    ))));
    gio::resources_register(&resources.expect("built by build.rs"));
    glib::set_application_name("Libre Download Manager");
    application::Application::default().run()
}
