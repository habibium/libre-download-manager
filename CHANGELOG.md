# Changelog

<!-- git-cliff: end of header -->
## 0.2.0-beta.3 (2026-12-30)

**On Windows, please update:** in 0.2.0-beta.1 and 0.2.0-beta.2, opening the settings closed the app.

This program downloads files, torrents and videos: over several connections at once, with pause and resume, from the
browser, on Linux, Windows, Mac and Android. The README shows what it can do. It is a beta: it passes its tests, now also
on real Windows systems, but few people have used it yet. Please
[report](https://github.com/habibium/libre-download-manager/issues/new/choose) what goes wrong.

### Fixed

- **Windows:** The settings open again
- **Windows:** The app says what went wrong when a keyboard shortcut fails, instead of doing nothing
- **Windows:** The hints below the links and the mirrors are no longer cut off
- **Windows:** Cancelling the search for a video leaves no private folder with its address and cookies behind
- **Mac:** The buttons of large dialogs stay within reach on small screens
- **Linux, Windows and Mac:** The app notices when yt-dlp cannot start on this computer, and says so
- **Linux and Mac:** The engine gets 10 seconds to start instead of 5, for slow computers

## 0.2.0-beta.2 (2026-12-29)

The first version in public. This program downloads files, torrents and videos: over several connections at once, with
pause and resume, from the browser, on Linux, Windows, Mac and Android. The README shows what it can do. It is a beta: it
passes its tests, but few people have used it yet, and version 0.2 of the Windows app has only been tested in part,
without a Windows computer. Please [report](https://github.com/habibium/libre-download-manager/issues/new/choose) what goes wrong.

It works like 0.2.0-beta.1. What is new:

- Every package brings the licenses of the libraries that it contains. The Android app shows them under **Settings ›
  About**.
- [CONTRIBUTING.md](https://github.com/habibium/libre-download-manager/blob/main/CONTRIBUTING.md) tells how to take
  part, and [SECURITY.md](https://github.com/habibium/libre-download-manager/blob/main/SECURITY.md) how to report a
  security problem.

## 0.2.0-beta.1 (2026-12-29)

Videos, and what other download managers are liked for. It is still a beta: it passes its tests, but few people have
used it yet. Please report what goes wrong.

- **Videos**: paste the address of a page with a video, or point at a video in the browser and press **Download**.
  Choose the quality, subtitles, only the sound, or videos of a playlist. This is the work of yt-dlp, which knows more
  than a thousand sites. On a computer, the app asks before it fetches the programs for it; on Android they are part of
  the app.
- **Everything on a page**: all files, pictures and videos that a page leads to in one list, to choose from. Numbered
  files come from one line, such as `photo[001-120].jpg`.
- **At the right time**: start later, only at certain hours, a slow mode, and sleep or shut down when all is done.
- **In order**: categories with folders of their own, rename and move, unpack ZIP, TAR and 7z, and change the order of
  the queue.
- **From more places**: FTP, saved logins, proxies, and a new link for a download whose old one has expired.
- **Everywhere**: in the apps for Linux, Windows, Mac and Android, the terminal and the browser extension.

What is different: `ldm add` does not add a link a second time while its download is still unfinished; `--again` does.
The Android app is larger, 19 instead of 6 MB, because of the programs for videos.

Not there yet: videos on the iPhone and iPad, whose system does not allow the programs for it; videos behind a login,
unless they are added from the browser on a computer; anything with copy protection.

<details>
<summary>Everything in detail</summary>

### New

- **Android:** Follow the finished engine: patterns, links on a page, plans, categories, new links, proxy and logins
- **Android:** Planned downloads wake the app, also while the device sleeps
- **Android:** Screens for the new features, and settings in groups
- **Android:** Videos in the form: a shared page is looked at, with quality, subtitles and lists to choose from
- **Android:** Bring Python, yt-dlp, FFmpeg and QuickJS along, from their own projects with pinned hashes
- **Android:** Keep compiled modules in less space, and better advice where a site wants proof; sizes of the parts
- **All:** Protocol for videos, plans, links, categories and logins
- **Mac, iPhone and iPad:** Know videos, plans, links, categories and logins
- **Mac, iPhone and iPad:** What the add dialog knows about videos, patterns and known links
- **Mac, iPhone and iPad:** Links on a page, in the clipboard, and logins
- **Mac, iPhone and iPad:** Plans, categories and more steps against errors
- **Mac, iPhone and iPad:** Follow the finished engine: programs in part, local network, and what videos allow
- **Engine:** Unpack zip, tar and 7z from strangers
- **Terminal:** Times to start and hours of the week in words
- **Terminal:** All settings as words that can be entered again, passwords hidden
- **Terminal:** Completions for the new commands and settings
- **Terminal:** Commands for videos, links, plans, categories, logins and the proxy
- **Engine:** Hours of the week in local time
- **Engine:** Hours, planned starts, queue order, categories, unpacking and more trackers
- **Engine:** Read addresses, patterns, texts and pages
- **Engine:** FTP, proxies, logins, new links for downloads and moving files
- **Engine:** Move torrents, and keep what only the engine can fetch from the hand-over
- **Engine:** Stop a move, and tell proxies a password only as they want it
- **Engine:** Videos in the queue, fetched by a client of their own
- **Engine:** Read pages that a server compresses without being asked
- **Browsers:** Keep file types, sites, sizes and Alt+clicks in the browser
- **Browsers:** Error codes and long requests to the app
- **Browsers:** Cookies as records, and the referrer next to them
- **Browsers:** Remember the playlists of videos that a tab loads
- **Browsers:** Run each page script only while its switch is on
- **Browsers:** Button on videos with a panel of qualities
- **Browsers:** Page with all links to choose from
- **Browsers:** Context menu for videos, selections and links of a page
- **Browsers:** Popup with downloads, videos of the page and more switches
- **Browsers:** Right to left, as the browser is written
- **iPhone and iPad:** Plans, categories, links on a page and new settings
- **Engine:** Keep awake, start at login, sleep or shut down at the end, run a program after each download
- **Engine:** Videos, with the settings for what a request leaves out
- **Linux:** Searches that end when nobody waits, long lists with check boxes, and what a video page offers
- **Linux:** Add videos, playlists, patterns and many links, later or unpacked
- **Linux:** What helps against the new errors, and menus for time, queue, name, link and unpacking
- **Linux:** Plans, categories, the clipboard and links on a page in the window
- **Linux:** Settings in six groups with a search, categories, proxy, logins, hours and programs for videos
- **Linux:** Undo for removed categories, and pictures of the new views
- **Linux:** One quiet line at a time below the list
- **Linux:** Call the end of a live stream like the other apps
- **Mac:** Videos, patterns, links on a page, plans, categories and new settings
- **Engine:** Run yt-dlp for pages and downloads, and fetch the programs for it
- **Engine:** Proxies of the system, and exceptions for the network around; tests with plans and categories
- **Browsers:** Open the app with an address to look at
- **Browsers:** Videos, links, running downloads and programs for the extension
- **Browsers:** A referrer for each link, and three downloads for the popup
- **Engine:** The private network is an entry of the bypass list, which can be taken out
- **Engine:** An app can tell the engine about the proxy of its system, as Android tells only apps
- **Terminal:** Videos, patterns, links on a page, plans, categories, a menu and the settings
- **Terminal:** New names in front of the ending, videos from lists of pieces, and tests in a real terminal
- **All:** Say why an archive was not unpacked
- **Windows:** Protocol 3, with error codes and questions that can be cancelled
- **Windows:** Links over FTP, times of day, command lines and qualities of videos as text
- **Windows:** Add videos, playlists, patterns and planned downloads
- **Windows:** Choose from the links on a page
- **Windows:** Why downloads wait or are slow, and a countdown
- **Windows:** Settings for categories, plans, videos, proxy and logins
- **Windows:** Rename, move, new link, unpack, queue, categories as filter, clipboard
- **Windows:** A list with check marks for videos, languages and links
- **Windows:** Show the video, its quality, subtitles and playlist in the dialog for adding
- **Windows:** A dialog for the links on a page
- **Windows:** Settings in the groups of the design guide
- **Windows:** Banners for plans and the clipboard, categories, queue and new commands
- **Windows:** Plan running downloads, open what is left of deleted archives, and only offer to unpack what the engine can
- **Windows:** Advice for videos, proxies and logins, and docs about the new views
- **Windows:** Jobs whose processes end with the engine
- **Windows:** Start waiting downloads at once, logins and proxies after an error, and the name that a file really got

### Faster

- **Browsers:** Rows for links only as far as somebody scrolls

### Fixed

- **Android:** The programs find their libraries by themselves; only pages that are shared are searched for a video
- **Android:** Show no passwords of addresses, undo keeps the time of planned downloads, and ask again if there are several videos
- **Android:** Python for 32-bit ARM finds itself and its modules
- **Android:** Wait until the system has judged the clipboard, and test the offer
- **Mac, iPhone and iPad:** Buttons, notices and lists with large text and little room
- **Mac, iPhone and iPad:** Answers nobody could give, folders named like apps, and the countdown over an empty list
- **Mac, iPhone and iPad:** Undo puts planned downloads back into the queue with their time
- **Mac, iPhone and iPad:** Ask again if there are several videos where nobody has waited for the answer
- **Mac, iPhone and iPad:** Offer the settings of the proxy when it refuses
- **Mac, iPhone and iPad:** Show no passwords of addresses
- **Engine:** Unpack all files of a ZIP archive without ZIP64, and notice what follows the end
- **Terminal:** Offer the programs that make videos better, and a login after a plain 401
- **Terminal:** Each language of the subtitles once, and no hint about pages where nobody asked
- **Terminal:** Tell pages with a video from video files
- **Terminal:** No password of an address in lists, errors and JSON, and links without a scheme
- **Terminal:** Completion in bash neither runs nor expands names from strangers
- **Terminal:** No control characters for the terminal in JSON
- **Terminal:** No command made of a stranger's address, and no password in errors
- **Terminal:** Load a known link once more or tell where it is, and never cut one
- **Engine:** Open at once even if a large folder is left behind, and mind a drive that hangs
- **Engine:** Videos give back their part of a limit within seconds
- **Engine:** Leave no empty folder behind after a video that failed
- **Engine:** A download that ends right before the shutdown keeps its result; test the end of waiting for a link
- **Engine:** Pause a download that has ended the engine three times
- **Engine:** Moving files loses nothing, and holds up nobody
- **Engine:** A pattern does not make gigabytes of a long link
- **Engine:** An archive that waits for its turn can be paused, cancelled and removed
- **Engine:** A pause ends what was resumed by hand outside of the download hours
- **Engine:** Rest between the end of the countdown and whoever carries it out
- **Engine:** Other sites do not hear the address of a page
- **Engine:** Forget the password in an address with the end of its download
- **Engine:** Whoever comes further with every start is not to blame for its end
- **Browsers:** Files that run in pages must not end with a function in Firefox
- **Browsers:** Upright videos, full screen, covers and the focus of the button on videos
- **Browsers:** Choosing in the popup, and Alt+click in Firefox
- **Browsers:** No stream of the page for a link, and other extensions may write into the button
- **Browsers:** Qualities whose height a site does not tell
- **Browsers:** Cookies go along only where the browser itself sends them
- **Browsers:** A click counts only if nothing of the page lies above, also on pages with a zoom
- **Browsers:** A frame cannot name another site, and an invalid link ends nothing
- **Browsers:** The popup asks for no other site either, whatever a frame says about itself
- **Browsers:** Ask again if there are several videos where only one was seen
- **Browsers:** Split requests that are too long for the app, take FTP links, and show no passwords
- **Engine:** Read sizes in answers that are not written in Latin letters
- **Engine:** Do not wait for the user's answer to a question of the system
- **Linux:** Dialogs fit a narrow window with large text
- **Linux:** Nothing of the settings stays behind when they are closed
- **Linux:** Names for the buttons of selected downloads where their labels are hidden
- **Linux:** Fill the list of categories before it opens
- **Linux:** Undo puts planned downloads back into the queue with their time
- **Linux:** No passwords of addresses on the screen, and a login for exactly the server that asked
- **Linux:** Keep everything that is opened while the engine starts
- **Linux:** The list of categories follows changes from elsewhere
- **Linux:** What is typed in the settings stays until it is confirmed
- **Mac:** The default proxy exception is public
- **Engine:** Prefer a fast JavaScript runtime, and keep temporary files in our folder
- **Engine:** The videos of a channel instead of its lists
- **Engine:** Odd folder names, formats that keep changing, and a bar that never goes back
- **Engine:** Titles cannot pass for messages of yt-dlp, whatever numbers they hold
- **Engine:** Ask a program again that did not start once
- **Engine:** Look for a new yt-dlp although the clock was wrong once
- **Browsers:** Take FTP links, which the engine loads as well
- **Linux:** Quote the program in the menu entry where its folder needs it
- **Terminal:** The menu means the download, empty settings mean none, and a playlist takes its folder along
- **Windows:** Move files and renew links without holding up other commands, and offer FFmpeg when only that is missing
- **Windows:** Leave no broken link to clang behind in the cache of cargo-xwin, and name the end of a live stream
- **Windows:** Undo puts planned downloads back into the queue with their time
- **Windows:** Keep everything that is opened while the engine starts
- **Windows:** Offer a login when a server wants one, and the proxy when that refuses
- **Windows:** The password of the proxy has a hidden field of its own
- **Windows:** Show no passwords of addresses
- **Windows:** Ask again if there are several videos, and tell the page of its links

</details>

## 0.1.0-beta.1 (2026-12-25)

The first version to try. It is a beta: it passes its tests, but few people have used it yet. Please report what goes
wrong.

- **Fast**: a file comes over several connections and from the fastest mirrors, also for files on GitHub.
- **Reliable**: downloads go on after a pause, a crash or a restart, and checksums reveal damaged files.
- **In your hands**: priorities, a queue, speed limits, and undo for whatever you remove.
- **Torrents**: magnet links and `.torrent` files, with a choice of files at any time.
- **Clear**: speed, the parts of a file, its sources and the last days as charts, and advice when something fails.
- **At home everywhere**: an app of its own for Linux, Windows, Mac and Android, and `ldm` for the terminal, as a full
  screen or with commands for scripts.
- **In the browser**: an extension for Chromium, Firefox and their relatives hands downloads over.

Not there yet: updates by itself, torrents of version 2 only, and web seeds. The app for iPhone and iPad has to be built
with an Apple developer account.

<details>
<summary>Everything in detail</summary>

- **Android:** Add the icon
- **Android:** Add texts, symbols and system rules
- **Android:** Run the engine and follow what it reports
- **Android:** Keep downloading in the background
- **Android:** Add the screens
- **Android:** Explain why a server at home needs a permission
- **Android:** Work out what charts, file trees and helpful errors need
- **Android:** Follow torrents, take back removals and read torrent files
- **Android:** Draw speeds, days and parts
- **Android:** Details, statistics, selection and choice of files
- **Android:** Mirror charts, name the days and tell sent from received by hue
- **Android:** Undo every removal and offer what helps right in the list
- **Android:** List and choose the files of real torrents
- **Android:** Say what helps when nobody has a torrent or its files are gone
- **Mac, iPhone and iPad:** Add the data model and the engine interface
- **Mac, iPhone and iPad:** Recognise links and speeds
- **Mac, iPhone and iPad:** Add the logic of the download list
- **Mac, iPhone and iPad:** Add the logic of the add dialog and the settings
- **Mac, iPhone and iPad:** Talk to the background engine
- **Mac, iPhone and iPad:** Register with browsers and install the ldm command
- **Mac, iPhone and iPad:** Add the macOS app
- **Mac, iPhone and iPad:** Run the engine inside the phone app and pass downloads to the system
- **Mac, iPhone and iPad:** Track downloads that end in the background and links from the share sheet
- **Mac, iPhone and iPad:** Add the app icons
- **Mac, iPhone and iPad:** Keep phone downloads out of backups and inside the documents folder
- **Mac, iPhone and iPad:** Add the iPhone and iPad app with a share extension and a shortcut action
- **Mac, iPhone and iPad:** Let downloads wait while the phone has no network
- **Mac, iPhone and iPad:** Follow engine settings from the whole form, run the Rust tests on the Mac, format the code
- **Mac, iPhone and iPad:** Speak version 2 of the engine's protocol
- **Mac, iPhone and iPad:** Add what charts, file trees and advice are made of
- **Mac, iPhone and iPad:** Undo instead of questions, details, statistics and priorities
- **Mac, iPhone and iPad:** Add torrents, checksums and mirrors to the add dialog's logic
- **Mac, iPhone and iPad:** Torrents, details and statistics from the embedded engine
- **Mac, iPhone and iPad:** One switch per priority for several downloads
- **Mac, iPhone and iPad:** List the files behind web links to torrents, leave removed downloads alone
- **Mac, iPhone and iPad:** Colours, symbols and bars that both apps share
- **Mac, iPhone and iPad:** Charts of speed, days and the parts of a file
- **Mac, iPhone and iPad:** Rows, menus, filters, undo and empty states for the list
- **Mac, iPhone and iPad:** Details of a download and statistics of all
- **Mac, iPhone and iPad:** Torrents, priority, checksum and mirrors in the add dialog
- **Mac, iPhone and iPad:** Settings for mirrors, proxies, sending and ports
- **Mac, iPhone and iPad:** Open magnet links and torrent files
- **Mac, iPhone and iPad:** Exact values of charts with the arrow keys, dates below their bars
- **Terminal:** Add the ldm command
- **Terminal:** Say when a setting was out of range
- **Terminal:** Run in Windows consoles
- **Terminal:** Details, priorities, statistics, torrents and mirrors
- **Terminal:** Lighter charts and lines that fit
- **Terminal:** Drawing, keys and terminal handling for a full screen
- **Terminal:** Full screen with list, details and statistics
- **Terminal:** Completions for bash, zsh and fish
- **Engine:** Serve the engine over the local JSON-RPC API
- **Engine:** Tell clients about a deliberate shutdown
- **Engine:** Serve a named pipe and stop with the session on Windows
- **Engine:** Use the Downloads folder on macOS
- **Engine:** Let the app show notifications on macOS
- **Engine:** Segmented downloads with queue, retry, resume and speed limits
- **Engine:** Store files the way Windows needs it
- **Engine:** Hand running downloads to another downloader
- **Engine:** Mark finished files as downloads on macOS
- **Engine:** Hold downloads while there is no usable network
- **Engine:** Priorities, details and statistics
- **Engine:** Compare finished files with a checksum
- **Engine:** Choose between the addresses of a host
- **Engine:** Learn checksums and the target of redirects from the server
- **Engine:** Fetch parts of a file from mirrors
- **Engine:** An interface for a torrent client
- **Engine:** Torrents in the list, the queue and the statistics
- **Browsers:** Capture browser downloads
- **Browsers:** Capture downloads in Firefox
- **Browsers:** Say when the browser withholds access to websites
- **Browsers:** Magnet links and torrent files
- **iPhone and iPad:** Pages beside the list, several downloads at once
- **iPhone and iPad:** Take magnet links and torrent files from the share sheet
- **iPhone and iPad:** Files of torrents from the embedded engine
- **Engine:** Reach the engine through a named pipe on Windows
- **Engine:** Keep state and socket where macOS apps keep theirs
- **Linux:** Add the app icon, desktop entry and AppStream metadata
- **Linux:** Add the GTK app
- **Linux:** Ask before clearing failed downloads that can be continued
- **Linux:** Stay stopped after the engine was stopped elsewhere
- **Linux:** Reconnect when the app is opened again
- **Linux:** Draw charts for speed, parts and days
- **Linux:** Recognise checksums in the forms they are published in
- **Linux:** Know what helps against which error
- **Linux:** Notice a drive that is too small for the queue
- **Linux:** Remember window size and hints
- **Linux:** Show the files of a torrent as a tree with check boxes
- **Linux:** Add a page with statistics
- **Linux:** Add a page with everything about a download
- **Linux:** Give charts the colours of the theme
- **Linux:** New layout with details and statistics next to the list
- **Linux:** Say what helps when nobody shares a torrent
- **Mac:** Details and statistics beside the list
- **Browsers:** Hand browser downloads to the engine
- **Browsers:** Register with the browsers and open the app on Windows
- **Browsers:** Open the app on macOS
- **Torrents:** Torrent files, magnet links and storage
- **Torrents:** Wire protocol, piece selection, trackers, DHT and local discovery
- **Torrents:** Shared port, discovery and port forwarding
- **Torrents:** Connections, swarm and magnet links
- **Torrents:** Show how far the check is, and test the library for phones
- **Windows:** Access rights, processes, registry, folders and console
- **Windows:** Name, version and icon for the programs
- **Windows:** Installer for the current user
- **Windows:** Protocol types of the Windows app
- **Windows:** Talk to the engine over a named pipe and start it on demand
- **Windows:** Find links and read speed limits like the Linux app
- **Windows:** View models for the list, adding downloads and settings
- **Windows:** WinUI 3 project with one instance per engine
- **Windows:** List of downloads
- **Windows:** Dialog to add downloads
- **Windows:** Settings
- **Windows:** Main window with dialogs, messages and shortcuts
- **Windows:** Say how to load the extension in Firefox
- **Windows:** Speak version 2 of the protocol
- **Windows:** Ask for details and torrents without delaying commands
- **Windows:** Understand magnet links, torrent files and checksums
- **Windows:** Charts as data that draws itself
- **Windows:** Know what helps against errors and too little space
- **Windows:** Icons of Explorer and the recycle bin
- **Windows:** View models for details, statistics, torrents, undo and several downloads
- **Windows:** One component for all charts
- **Windows:** Figures in a row and keys for charts
- **Windows:** Symbols for new commands and icons for files
- **Windows:** Choose files of a torrent in a tree
- **Windows:** Details of a download
- **Windows:** Statistics
- **Windows:** Torrents, checksum, mirrors and priority when adding
- **Windows:** Settings for mirrors, proxies and torrents
- **Windows:** New window with list, details and pages
- **Windows:** Drop torrent files onto the dialog for adding
- **Windows:** The installer offers to open magnet links and torrent files
- **Windows:** Advice for torrents, which stay in their folder
- **Windows:** Say why the app had to close, and keep the reason in a file
- Define the workspace, data model, engine API and IPC protocol
- Torrents in ldmd and in the library for phones

</details>
