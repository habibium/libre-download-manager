# Videos

With `media` in `download.add`, the engine fetches the video or sound of a web page instead of the page itself. That
is a download like all others: same list, same queue, same limits, same API. Finding and fetching is the work of
[yt-dlp](https://github.com/yt-dlp/yt-dlp), which knows more than a thousand sites, and of FFmpeg.

The engine keeps the list, names, limits and state, and starts no programs itself. It leaves that to a `MediaClient`
(`ldm-engine/src/media.rs`); `crates/ldm-media` is ours. `ldmd` and `ldm-ffi` plug it in through the Cargo feature
`videos`, which is on by default.

## How it works

| Module | Role |
|---|---|
| `run` | One video: starts yt-dlp, follows what it says, gives up what hangs, finishes live streams |
| `arguments` | How yt-dlp is called |
| `page` | What a page offers, and what was chosen |
| `progress` | One bar for picture and sound |
| `trouble` | What yt-dlp complains about, in sentences that help |
| `process` | Programs that never outlive the engine |
| `desk` | The private folder of a run, with the address and the cookies |
| `proxy` | The user's proxy for programs that make their own connections |
| `programs`, `install`, `catalogue` | Finds, fetches and renews the programs |

In the engine, `engine/media.rs` does for a video what `transfer.rs` does for a file.

1. A hidden folder is made next to where the file will be, `.video-12.part` for example. yt-dlp writes only into it,
   and always under the name `media`.
2. yt-dlp reads the page ("Reading the page") and names the title, the formats it has chosen and their sizes. If
   there is data of other formats in the folder, it is deleted.
3. Picture and sound arrive one after the other. `total` is the sum of both. Where the site does not tell their
   length, it is estimated from the pieces so far, but the bar never goes back.
4. FFmpeg joins them ("Joining picture and sound").
5. The engine takes the file, makes a name from the title as for any other name from a stranger, marks the file as
   coming from the internet, and moves it out without replacing anything. The hidden folder is deleted.

**Pausing** asks yt-dlp to end, waits three seconds and then kills it. The folder stays, and yt-dlp goes on from it,
also after a restart. Every start reads the page again, because the addresses of videos hold for a few hours only. The
formats of the last time are asked for first.

**Trouble** that may pass counts as one attempt of `Settings::max_retries`, with the usual pauses in between. If data has
arrived, the count begins again. A program that shows no sign of life is ended: after two minutes while it reads the page,
one while it loads, and five without any change of its files while FFmpeg works. A pause that a site asks for does not
count.

**Limits.** yt-dlp reads its limit when it starts. If the user changes one, it is started again within two seconds and
goes on where it was. The same happens when others need a part of the common limit; a larger share is passed on more
slowly, because every start costs the site another look at the page. `connections` are the pieces of a stream that
are fetched at once. A video in a single file has one connection, as far as yt-dlp does not divide it itself.

**Live streams** are recorded from now on until they end. Pausing, a shutdown, a lost network or the end of the download hours
end the recording, and what is there becomes a finished file. After a crash, that happens at the next start. FFmpeg fetches them, so they obey no
speed limit.

**Folders and plans.** Categories, planned starts, download hours and "already in the list" work as for files. The category is
that of videos or music, by the format that was asked for, because the hidden folder has to be on the drive of the finished
file from the beginning. A video can be renamed and moved when it is finished.

**Proxies.** `Settings::proxy` holds for the programs as well. What the engine finds in the environment or in the settings of the
system goes to them through variables, as does a proxy set by hand. A variable knows only names as exceptions. So the engine
settles for the page itself whether networks such as `<local>` or `10.0.0.0/8` apply, and names its host. A proxy that
makes no sense is an error, and never a reason to go around it.

## What is chosen

| Format | Is |
|---|---|
| `best` | The best picture and sound. The file is an MP4 if it can hold them, else WebM or MKV |
| `compatible` | H.264 and AAC in an MP4, even if there is more in another format. Nothing is converted, so it stays what the site has if there is no H.264 |
| `audio` | Only the sound, as the site has it |
| `mp3` | The same, converted to MP3 with about 190 kbit/s |

`max_height` counts the shorter side of the picture. If all pictures are larger, the smallest one is taken. Subtitles of the
wanted languages go into the file, also those that a program has written, if there are no others; a language that
is missing is no error. Without FFmpeg there is only what a site has in a single file, on YouTube with 360 lines.

## Privacy and safety

- **Titles, names and pages come from strangers.** They become neither arguments nor paths. yt-dlp says what it knows
  in lines with a mark that is new for every run, so a title cannot forge one. Only the last part of the file name that
  it reports is used, and that has to be `media`.
- **Nothing of the user's own yt-dlp** has a say: no configuration, no plug-ins, no commands after a download.
- **Arguments can be read by everybody on the computer**, so nothing private is in those of yt-dlp. The address, which may
  hold a token, and the cookies are in files, a proxy with its password is in the environment. FFmpeg is the exception:
  while it records a live stream, its arguments hold the address of the stream, with the token that the site has put in it,
  and cookies that the site has set during the visit. yt-dlp knows no other way. Cookies of the user stay out of there,
  because such streams are refused, except for the case [below](#not-possible).
- **The page** on which the browser found the address (`referrer`) is not told to yt-dlp.
- **Cookies** are used only after the site has refused without them, because sites may block accounts that download a
  lot. They are in a file with the rights `0600`, in a folder of the engine with `0700`, for as long as yt-dlp runs. What a
  crash leaves there is deleted at the next start. With the finished file, they are deleted from the list, too.
- **No process stays.** On Linux and the Mac, each program is started in a group of its own by `/bin/sh`, together with
  a second process that waits for the end of a pipe. When the engine closes it, or dies in whatever way, that process ends
  the whole group. On Windows, a job object does the same.
- **Memory.** Lines are read up to 1 MB, the description of a page up to 48 MB, and everything longer is dropped. At most three
  pages are read at the same time for `media.inspect`.
- The preview picture is fetched by the engine, and not from the user's own network unless the page is there as well.

## The programs

| | For | Without it |
|---|---|---|
| yt-dlp | everything | no videos |
| FFmpeg | joining, MP3, subtitles, live streams | only files with both, which are often small |
| A JavaScript runtime | YouTube | formats are missing, or all of them |

`media.tools` tells which ones there are. Programs of the user are taken from `PATH` and from the usual folders that apps on
the Mac do not hear about. yt-dlp has to be from 2025-11-12 or later, Deno 2.3, Node.js 22, Bun 1.2.11, QuickJS-ng 0.12.
Of a yt-dlp of the user and one of our own, the newer one is taken.

**Nothing is fetched before `media.install_tools`.** That gets what is missing, about 80 to 100 MB, into the folder
`tools` of the state, over the transport of the engine. Every file has to match its SHA-256, is started once as a test, and
is then moved into place in one step. A version that is in use stays until nobody needs it any more. `media.remove_tools`
deletes everything again and also ends an installation that is still running.

| | From | Checked with | Renewed |
|---|---|---|---|
| yt-dlp | the official releases of [yt-dlp](https://github.com/yt-dlp/yt-dlp/releases) | `SHA2-256SUMS` of the release | daily check |
| FFmpeg | [static-ffmpeg-binaries](https://github.com/shaka-project/static-ffmpeg-binaries) of the Shaka project | hash in `catalogue.rs` | with a new version of this program |
| QuickJS-ng | the official releases of [quickjs-ng](https://github.com/quickjs-ng/quickjs/releases) | hash in `catalogue.rs` | with a new version of this program |

**Why yt-dlp as a folder.** The variant in a single file unpacks 100 MB at every start, and leaves them in the temporary folder
whenever it is killed, which happens with every pause. The one with 3 MB needs a Python and cannot pretend to be a
browser, which some sites want.

**Why this FFmpeg.** Files of strangers go through it, so its age matters. In December 2026 there were:

| | Version | Size | Systems |
|---|---|---|---|
| shaka-project/static-ffmpeg-binaries | 8.1.2, November 2026 | 35 to 54 MB, a single file | Linux, Mac, Windows x64 |
| yt-dlp/FFmpeg-Builds, BtbN/FFmpeg-Builds | current | 45 to 208 MB, archives that need another decoder | Linux, Windows |
| Tyrrrz/FFmpegBin | 9.1 | 62 to 98 MB | all |
| eugeneware/ffmpeg-static | 6.1.1, December 2023 | 19 to 30 MB | no Windows on ARM |

The first one is built in public by GitHub from the sources, and contains what is needed here: libmp3lame and TLS, and the
usual codecs. On Windows on ARM, the variant for x64 runs. On the Mac it was built with a recent system. Should it not start on an
older one, 6.1.1 is taken instead.

**Why QuickJS-ng.** It has 1 to 3 MB instead of the 40 of Deno, and needs about ten seconds instead of two for the
scripts of YouTube. So a Deno, Node.js or Bun of the user goes first.

**Renewing.** Sites change all the time, and a yt-dlp of last month may be of no use. With `MediaSettings::update_tools`,
which is on by default, the engine looks for a new version at most once a day, and only when a video is fetched or looked at.
The current download goes on with the old one. If a page cannot be understood, it also tries the version of the last
night, at most every six hours, and then reads the page again. The yt-dlp of the user is never touched.

The signature of the checksums is not verified. Whoever can change releases of yt-dlp on GitHub could thus change what is
fetched; for FFmpeg and QuickJS-ng that is not enough.

To change the fixed versions, edit `catalogue.rs` and let the test look at all files:

```sh
cargo test -p ldm-media --lib -- --ignored everything_in_the_catalogue
```

## Phones

Android starts programs only from the folder with the libraries of the app, so the app has to bring them along. It
describes them in `Config::media` of `ldm-ffi`:

| Field of `MediaPrograms` | Is |
|---|---|
| `yt_dlp` | The command: the program and its first arguments. Ours follow after them. `{yt-dlp}` as an argument stands for the file with the code of yt-dlp |
| `yt_dlp_file` | That file as it came with the app: `yt-dlp` of a release, an archive that Python runs |
| `update_dir` | An empty private folder for newer copies of it. Without it, there are no updates |
| `environment` | Variables for yt-dlp and what it starts |
| `ffmpeg` | Path of FFmpeg |
| `js_runtime` | Kind and path: `quickjs:`, `deno:`, `node:` or `bun:` |

```kotlin
val libraries = applicationInfo.nativeLibraryDir
MediaPrograms(
    ytDlp = listOf("$libraries/libpython.so", "{yt-dlp}"),
    ytDlpFile = "$libraries/libytdlp.so",
    updateDir = "$filesDir/yt-dlp",
    environment = mapOf("SSL_CERT_FILE" to "$filesDir/certificates.pem"),
    ffmpeg = "$libraries/libffmpeg.so",
    jsRuntime = "quickjs:$libraries/libqjs.so",
)
```

- All paths are absolute. `TMPDIR` is set by the engine, to a private folder that is deleted after each run.
- The programs count as `Bundled`, and `is_ready` is true as soon as the command answers `--version`. The first call of
  `media_tools` waits for that.
- `install_media_tools` fetches only yt-dlp, 3 MB, and puts it into `update_dir` as `yt-dlp-2026.12.12`. The newest copy
  counts, unless the one of the app is newer. With `update_tools`, that happens by itself. `remove_media_tools` goes
  back to the one of the app.
- `/system/bin/sh` starts the command, see [above](#privacy-and-safety).
- FFprobe is not needed.

[android.md](android.md#programs-for-videos) tells where our app has its programs from.

Without this record, and always on the iPhone, where an app cannot start programs, `is_supported` is false and everything
about videos fails with `NoTools`.

## Not possible

- Videos with DRM, as most films and series of paid services have it.
- Videos with a password of their own. A login works only through cookies from the browser.
- Live streams that need a login, or go through a proxy that is not `http://`. FFmpeg fetches them, takes cookies
  only as arguments, and goes around other proxies.
- One case of that is left: a recorded stream with an encryption that only FFmpeg knows is handed to it by yt-dlp, with the cookies
  for that address, if the site wanted some.
- yt-dlp itself follows the addresses on a page. A hostile page could lead it to a service in the user's own network, as it
  could lead a browser there. The engine cannot prevent that.
- On Windows, no program can be asked to end. If a stream in pieces is stopped at the very moment in which one
  is added, that piece may be there twice, which are some seconds.

## Tests

`cargo test -p ldm-media` runs the engine with a fake of yt-dlp (`tests/support/fake.rs`), whose address says what it does:
hang, die, start children, ask for a login, write 60 MB of nonsense. The tests in `real.rs` use the real yt-dlp and FFmpeg with a
server on this computer, and do nothing if one of them is missing. No test asks a site on the internet.
