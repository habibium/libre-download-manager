use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=data");
    let target = Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("resources.gresource");
    let status = Command::new("glib-compile-resources")
        .args(["--sourcedir=data", "data/resources.gresource.xml"])
        .arg(format!("--target={}", target.display()))
        .status()
        .expect("glib-compile-resources is needed, it comes with the GLib development files");
    assert!(status.success(), "glib-compile-resources failed");
}
