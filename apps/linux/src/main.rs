mod add;
mod adding;
mod advice;
mod application;
mod category;
mod chart;
mod checklist;
mod checksum;
mod details;
mod engine;
mod files;
mod folder;
mod help;
mod links;
mod login;
mod memory;
mod menus;
mod model;
mod page_links;
mod preferences;
mod preferred_width;
mod renderer;
mod row;
mod space;
mod speed;
mod statistics;
mod ticker;
mod times;
mod video;
mod widgets;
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
