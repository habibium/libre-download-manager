use std::process::Command;

use ldm_testserver::{Resource, content_for};

use crate::support::*;

#[test]
fn finished_files_are_marked_as_downloads() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.mount("/tool.bin", Resource::new(content_for("/tool.bin", 2 * KB)));
        let id = t.add(t.server.url("/tool.bin?token=secret")).await;
        let info = t.delivers(id, file.content()).await;

        let shown =
            Command::new("/usr/bin/xattr").args(["-p", "com.apple.quarantine"]).arg(info.path()).output();
        let mark = String::from_utf8(shown.unwrap().stdout).unwrap().replace(r"\x20", " ");
        assert!(mark.contains(";Libre Download Manager;"), "{mark:?}");
        assert!(!mark.contains("secret"), "{mark:?}");
    });
}
