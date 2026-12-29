# Releases

Versions are `1.2.3`, before that `1.2.3-beta.1`, `1.2.3-beta.2` and so on; `alpha` and `rc` work too. Those are
marked as a pre-release on GitHub. The tag is the version with a `v` in front.

## Make one

1. Wait until the tests of `main` have passed.
2. On a new branch:

   ```sh
   scripts/prepare-release.sh 1.2.3-beta.4
   ```

   This writes the version into all files that name it, and lets [git-cliff](https://git-cliff.org) put the new
   features and fixes at the top of `CHANGELOG.md`.
   It stops if a library is missing in `licenses/rust-libraries.txt`. `node scripts/licenses.mjs` writes that file
   again, with [cargo-about](https://github.com/EmbarkStudios/cargo-about). The libraries of the Android app are in
   `licenses/android-libraries.txt`, by hand. The Windows app takes the texts of Microsoft from its packages.
3. Edit that part of `CHANGELOG.md`. It becomes the text of the release, so start with what matters to users.
   Nothing overwrites it later.
4. Commit it as `chore(release): 1.2.3-beta.4` and merge the branch without squashing.
5. Tag it and push the tag:

   ```sh
   git tag v1.2.3-beta.4 && git push origin v1.2.3-beta.4
   ```

`.github/workflows/release.yml` then builds all packages and publishes the release once all of them are there.
If one fails, **Re-run failed jobs** goes on from there.

To replace one part of a release, or add one that is missing:

```sh
gh workflow run release.yml -f tag=v1.2.3-beta.4 -f only=mac       # linux, android, windows, mac or all
```

A private repository pays for the minutes on GitHub's machines. Mac minutes count ten times and Windows minutes
twice, so a release takes far more of them than its duration suggests.

## Without GitHub's machines

Any package can also be built elsewhere, from the tag, and added by hand. Set `RUSTUP_TOOLCHAIN=stable` if that is
not the default.

| Package | Command | Result |
|---|---|---|
| Linux, extension | `make dist` | `target/dist` |
| Android | `make dist-android` | `target/dist` |
| Windows, on Linux | `make dist-windows`, see [docs/windows-installer.md](windows-installer.md#on-linux) | `target/dist` |
| Windows, on Windows | [docs/windows-installer.md](windows-installer.md#build-it) | `target/installer` |
| Mac, on one | `apps/apple/scripts/build.sh macos` | `apps/apple/build/dist` |
| Mac, from elsewhere | `make dist-mac MAC=host`, see [below](#the-mac-app-over-ssh) | `target/dist` |

```sh
scripts/publish-release.sh v1.2.3-beta.4 FILE...
```

This creates the release if there is none, replaces files of the same name, updates `SHA256SUMS` and takes the text
from `CHANGELOG.md` again. The workflow runs the same script.

### The Mac app over SSH

```sh
make dist-mac MAC=host REF=v1.2.3-beta.4
```

`host` is any name that `ssh` knows and that lets you in without a question. The script sends the sources of `REF`
there, by default the last commit, builds the universal app and fetches the `.dmg`. It opens no window, and what cargo
has compiled stays there for the next time.

| Variable | |
|---|---|
| `MAC_DIR` | Folder for all of it on the Mac, `ldm-build` in the home folder by default |
| `MAC_JOBS` | How many programs compile at the same time. Half of the cores leave room for whoever works there |

The Mac needs Xcode 26 or newer whose licence was accepted, [XcodeGen](https://github.com/yonaskolb/XcodeGen), and Rust
with both targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`. To keep Rust and XcodeGen apart from what
is installed there, put them below `MAC_DIR` and set `PATH`, `RUSTUP_HOME` and `CARGO_HOME` in the file `env.sh` in it.

A certificate is of no use this way until the keychain is unlocked in the same session, so sign on the Mac itself.

## Signing

| | |
|---|---|
| Android | The secrets `LDM_KEYSTORE_BASE64`, `LDM_KEYSTORE_PASSWORD` and `LDM_KEY_ALIAS` of the repository hold the key, see [docs/android.md](android.md). Android refuses updates that are signed with another one, so keep a copy of it |
| Windows, Mac | Not signed with a certificate yet. `package.mjs --sign` and the variables in `build.sh` are ready for one |
| Firefox | Not signed by Mozilla yet, see the README |
