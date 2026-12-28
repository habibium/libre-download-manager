//! Where our own copies of the programs come from. `docs/videos.md` explains the choice.

/// yt-dlp publishes its checksums with every release, as it has to be renewed all the time.
pub const YT_DLP: &str = "https://github.com/yt-dlp/yt-dlp";
/// Built every day. For sites that have changed since the last regular release.
pub const YT_DLP_NIGHTLY: &str = "https://github.com/yt-dlp/yt-dlp-nightly-builds";
pub const YT_DLP_CHECKSUMS: &str = "SHA2-256SUMS";
/// Runs with a Python that is there, as on Android.
pub const YT_DLP_PORTABLE: Release = Release { file: "yt-dlp", program: "yt-dlp", size: 3_080_686 };

/// These two change with releases of our own, so that their checksums can be in here.
pub const FFMPEG_VERSION: &str = "8.1.2-2";
pub const QUICKJS_VERSION: &str = "0.19.0";

/// A file in the releases of yt-dlp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Release {
    pub file: &'static str,
    /// In the archive.
    pub program: &'static str,
    /// Of the last known one.
    pub size: u64,
}

/// A program in a single file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// As in [`std::env::consts`].
    pub system: &'static str,
    pub processor: &'static str,
    pub is_musl: bool,
}

impl Target {
    pub const fn current() -> Self {
        Self {
            system: std::env::consts::OS,
            processor: std::env::consts::ARCH,
            is_musl: cfg!(target_env = "musl"),
        }
    }

    /// The archives hold a folder. The variant in a single file unpacks itself at every start, and leaves
    /// 100 MB in the temporary folder whenever it is killed.
    pub fn yt_dlp(self) -> Option<Release> {
        let release = |file, program, size| Some(Release { file, program, size });
        match (self.system, self.processor, self.is_musl) {
            ("linux", "x86_64", false) => release("yt-dlp_linux.zip", "yt-dlp_linux", 41_508_826),
            ("linux", "aarch64", false) => {
                release("yt-dlp_linux_aarch64.zip", "yt-dlp_linux_aarch64", 40_894_956)
            }
            ("linux", "x86_64", true) => release("yt-dlp_musllinux.zip", "yt-dlp_musllinux", 41_689_429),
            ("linux", "aarch64", true) => {
                release("yt-dlp_musllinux_aarch64.zip", "yt-dlp_musllinux_aarch64", 40_832_907)
            }
            ("macos", ..) => release("yt-dlp_macos.zip", "yt-dlp_macos", 55_660_414),
            ("windows", "x86_64", _) => release("yt-dlp_win.zip", "yt-dlp.exe", 23_971_608),
            ("windows", "aarch64", _) => release("yt-dlp_win_arm64.zip", "yt-dlp_arm64.exe", 23_269_836),
            _ => None,
        }
    }

    /// In the order in which to try them.
    pub fn ffmpeg(self) -> &'static [Pinned] {
        match (self.system, self.processor) {
            ("linux", "x86_64") => &[Pinned {
                url: "https://github.com/shaka-project/static-ffmpeg-binaries/releases/download/n8.1.2-2/ffmpeg-linux-x64",
                sha256: "9eac5b2b5076db5ff853a6fa0dcd6b8de7d0cac8481eadda6c47cd935825f1ee",
                size: 48_299_480,
            }],
            ("linux", "aarch64") => &[Pinned {
                url: "https://github.com/shaka-project/static-ffmpeg-binaries/releases/download/n8.1.2-2/ffmpeg-linux-arm64",
                sha256: "6e7b1d7d1aa8c35e3fedd78a140aa0968717aeb7386ecfb0ee00773d9f0a4503",
                size: 36_523_320,
            }],
            // Built on a new system. The second one is older and starts on every Mac.
            ("macos", "aarch64") => &[
                Pinned {
                    url: "https://github.com/shaka-project/static-ffmpeg-binaries/releases/download/n8.1.2-2/ffmpeg-osx-arm64",
                    sha256: "bae78d9849a6e99eadcc83872f4de68adbd149d0847290bbada612d25c12f15e",
                    size: 34_833_592,
                },
                Pinned {
                    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-darwin-arm64",
                    sha256: "a90e3db6a3fd35f6074b013f948b1aa45b31c6375489d39e572bea3f18336584",
                    size: 45_568_216,
                },
            ],
            ("macos", "x86_64") => &[
                Pinned {
                    url: "https://github.com/shaka-project/static-ffmpeg-binaries/releases/download/n8.1.2-2/ffmpeg-osx-x64",
                    sha256: "241c8d5718ceb8b6741887cc13b70cf2b07bf5393356407c83fafe798d0b0930",
                    size: 42_745_472,
                },
                Pinned {
                    url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-darwin-x64",
                    sha256: "ebdddc936f61e14049a2d4b549a412b8a40deeff6540e58a9f2a2da9e6b18894",
                    size: 78_862_176,
                },
            ],
            // Windows on ARM runs programs for x64 as well.
            ("windows", "x86_64" | "aarch64") => &[Pinned {
                url: "https://github.com/shaka-project/static-ffmpeg-binaries/releases/download/n8.1.2-2/ffmpeg-win-x64.exe",
                sha256: "e86f2793c73ae6ab4256428a7b5a75a3d323fcd743a7272a948e77f916a87da0",
                size: 53_738_496,
            }],
            _ => &[],
        }
    }

    pub fn quickjs(self) -> &'static [Pinned] {
        match (self.system, self.processor) {
            ("linux", "x86_64") => &[Pinned {
                url: "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-linux-x86_64",
                sha256: "a3ccc5e977de30b9441a9100fa07479f2e307330d9df6cd62dec0ea7e14393cb",
                size: 2_813_896,
            }],
            ("linux", "aarch64") => &[Pinned {
                url: "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-linux-aarch64",
                sha256: "c2169b136a273bd2663285eced4f6a192ed2d1786bc29e3e24b723dbd4ddbf12",
                size: 2_795_320,
            }],
            ("macos", "aarch64") => &[Pinned {
                url: "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-darwin-arm64",
                sha256: "7d5cb645b74e3c3f69b5b3b1c0467851d8d6e597c6edff12f60492a5af09e662",
                size: 1_414_128,
            }],
            ("macos", "x86_64") => &[Pinned {
                url: "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-darwin-x86_64",
                sha256: "e1238931b00aa6957cd47d87708d01004c316be42e35bc973e54b519f75ea0a1",
                size: 1_236_048,
            }],
            ("windows", "x86_64" | "aarch64") => &[Pinned {
                url: "https://github.com/quickjs-ng/quickjs/releases/download/v0.19.0/qjs-windows-x86_64.exe",
                sha256: "b1315b129faab4fd7fa466946289f33446917476e86cbb5ad523124318e6628c",
                size: 1_979_896,
            }],
            _ => &[],
        }
    }
}

/// The checksum of a file in a list such as `sha256sum` writes.
pub fn checksum_of(file: &str, list: &str) -> Option<String> {
    let hash = list.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file).then_some(hash)
    })?;
    (hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const TARGETS: [Target; 8] = [
        Target { system: "linux", processor: "x86_64", is_musl: false },
        Target { system: "linux", processor: "aarch64", is_musl: false },
        Target { system: "linux", processor: "x86_64", is_musl: true },
        Target { system: "linux", processor: "aarch64", is_musl: true },
        Target { system: "macos", processor: "aarch64", is_musl: false },
        Target { system: "macos", processor: "x86_64", is_musl: false },
        Target { system: "windows", processor: "x86_64", is_musl: false },
        Target { system: "windows", processor: "aarch64", is_musl: false },
    ];

    #[test]
    fn every_computer_gets_all_three() {
        for target in TARGETS {
            assert!(target.yt_dlp().is_some(), "{target:?}");
            for pinned in [target.ffmpeg(), target.quickjs()] {
                assert!(!pinned.is_empty(), "{target:?}");
                for file in pinned {
                    assert!(file.url.starts_with("https://github.com/") && file.sha256.len() == 64);
                }
            }
            let is_current = |url: &str, version: &str| url.contains(&format!("{version}/"));
            assert!(is_current(target.ffmpeg()[0].url, FFMPEG_VERSION));
            assert!(is_current(target.quickjs()[0].url, QUICKJS_VERSION));
        }
        assert!(Target { system: "ios", processor: "aarch64", is_musl: false }.yt_dlp().is_none());
    }

    #[test]
    fn checksums_from_a_list() {
        let hash = "AB".repeat(32);
        let list = format!("{}  yt-dlp\n{hash}  yt-dlp_linux.zip\nshort  c\n", "1".repeat(64));
        assert_eq!(checksum_of("yt-dlp_linux.zip", &list), Some("ab".repeat(32)));
        assert_eq!(checksum_of("yt-dlp", &list), Some("1".repeat(64)));
        assert_eq!(checksum_of("c", &list), None);
        assert_eq!(checksum_of("linux.zip", &list), None);
        assert_eq!(checksum_of("x", &format!("{hash} *x")), Some("ab".repeat(32)));
    }
}
