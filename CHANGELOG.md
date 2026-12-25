# Changelog

<!-- git-cliff: end of header -->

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
