# Design guide

Every app looks native on its system. This guide settles what they show, how data is drawn and which words
are used, so that somebody who knows one of them knows them all.

## Principles

- **Answer the question behind the view.** Is it running? How long will it take? Why is it slow? Did it work?
- **Show, then explain.** A chart or map first, the exact figure next to it, details on demand.
- **Say what helps.** Every error names the reason and offers the next step as a button. Empty views say how
  to begin. An option explains its effect, not its mechanism.
- **Quiet by default.** Only running downloads move. Colour means something or is left out.
- **Nothing is lost by accident.** Whatever deletes data asks first or can be undone.

## Views

**Downloads.** The list, with filters for all, active and finished, and a search. While something runs, the top
shows the speed of everything with a small graph of the last minute. A row has the type of the file, its name,
progress, and the ready-made summary. A priority other than normal and a verified file are marked by a symbol
with a text for screen readers.

**Details** of one download, next to the list where there is room and as a page of its own where there is not:

| Section | Shows |
|---|---|
| Speed | Graph of up to five minutes, with the current, average and highest speed. A line marks a limit |
| Parts | Map of the file: which stretches are there, which are arriving, and where the connections are |
| Sources | Each server, mirror or proxy with its connections, speed and its share of the file, and why one is not used |
| Files | Torrents: tree with progress and check boxes |
| Peers | Torrents: address, program, speeds, progress |
| About | Address, folder, dates, time it took, checksum and whether it matched, whether it can be resumed |

A section without content is left out. Address and checksum can be copied.

**Statistics.** Speed of the last five minutes, downloaded today, in 7 and in 31 days, a bar for each day, the
total since the start, and the free space next to what the queue still needs. Warn if it does not suffice.

**Add.** One field takes links and magnet links, one per line; torrent files come by drag and drop or a file
dialog. For a torrent, its files are listed with check boxes before it starts. Folder and priority are visible,
the rest (name, connections, speed limit, checksum, mirrors, start paused) is behind "More options".

**Add, for videos.** While somebody types, `links.read` tells what the links are. A single one of the kind `media` is
looked up at once with `media.inspect`; for a `page` there is a button "Look for a Video". The form then shows the
picture, title, channel and length, and asks for

- **Quality**: "Best", each height with its size such as "1080p · 310 MB", "Sound only", "Sound only as MP3". The
  choice starts with what the settings say. "Plays everywhere (MP4)" is a switch next to it.
- **Subtitles**, if there are any, several at a time.
- **Which videos**, for a playlist: a list with check boxes, all chosen. They go into a folder with its name.

**Add, for many.** Links with a pattern count as what they stand for: "120 links", with a way to look at them. "More
options" also holds the time to start and whether to unpack. If a link is in the list already, ask: "Already in
the list. Download again?"

**Programs for videos.** If they are missing, the place of the video says so instead: "Videos need yt-dlp and FFmpeg.
Both are free and come from their projects on GitHub (72 MB)." with the button "Get Them", then the progress, then
the video. Never fetch them without being asked.

**Links on a page.** From the menu: an address, then a list with check boxes, a filter by category and a search. The
chosen ones go into a folder with the name of the page.

**Plans.** A banner above the list tells why nothing runs: "Downloads wait until 01:00", or that the slow mode is on
while something runs. The menu has "Slow Mode" as a switch and "When Everything Is Done": nothing, sleep, shut down.
In the last minute a banner counts down, "Shuts down in 43 seconds", with "Cancel" as its button.

**What a download offers**, next to what it had:

| When | Offer |
|---|---|
| `needs_new_link` | "Get New Link" opens the `page` in the browser and calls `download.await_link`; the row then says "Click the download in the browser". Without a page, or by hand: a field for the new link |
| `is_page` | "Look for a Video" |
| `start_at` | "Start Now", "Change Time" |
| Queued | "Move Up", "Move Down", "To the Top", "To the End" |
| Finished archive | "Unpack", or "Open Unpacked Folder" |
| Always | "Rename", "Move to Folder" |

**Categories** filter the list next to all, active and finished ones, with only those that have downloads. Their
symbols are the ones of the file types.

**Settings** in these groups, in this order:

| Group | Holds |
|---|---|
| General | Folder, sort into folders and the categories, start at login, offer links from the clipboard |
| Downloads | Simultaneous ones, connections, attempts, keep awake, unpack, delete unpacked archives, program to run after each |
| Speed and times | Limit, slow mode with its limit and hours, hours for downloads |
| Videos | Quality, format, subtitles, the programs with version, update and removal |
| Network | Proxy, logins, mirrors, proxies for GitHub |
| Torrents | What it had, and more trackers |

**Clipboard.** When the window gets the focus and the clipboard holds a link of the kind `file`, `torrent` or `media`
that was not offered before, a quiet bar offers it once. Never look at the clipboard in the background.

## Charts

- Download has the accent colour of the system, upload a second one that differs in brightness, too.
- The vertical axis starts at zero and ends at a round number. Two or three faint lines with a unit are enough.
- Straight lines between samples: smoothing would invent speeds. A filled area below the download line.
- The time runs to the right and ends now. New samples arrive once a second; charts do not animate in between,
  and never when the system asks for less motion.
- The map uses the accent colour in proportion to completeness on a neutral ground. The positions of
  connections are marked by shape or outline, not by colour alone.
- Every chart has a text for screen readers with its essence, such as "3.2 MB/s, 2.9 MB/s on average".
- Ask the engine for details and statistics only while they are visible, once a second.

## Words

| Use | Not |
|---|---|
| Download, folder, link | Task, directory, URL |
| Parts, connections | Chunks, segments, threads |
| Mirror, proxy | CDN, node |
| Priority: High, Normal, Low | Urgent, 1 to 5 |
| Verified | Integrity OK, checksum passed |
| Seeding, "sent" | Uploading, leeching |
| Video, sound | Media, stream, audio track |
| Unpack | Extract, decompress |
| Slow mode | Throttling, traffic mode |
| Programs for videos | Dependencies, binaries, tools |

Sentence case, or title case where the system does it that way. No exclamation marks, no small labels in
capitals above headings, and no text that only repeats what is visible.

## Learned from the Linux app

The first app after this guide, so others can copy what worked:

- **One layout.** The list is always there. Details and statistics open next to it from about 860 units, and
  replace it as a page with a way back below that. Without either, the list has all the room. The filter stays
  at the same place in every layout.
- **One chart.** Pointer, keys, colours, texts for screen readers and mirroring live in one component; each kind
  of chart is plain data that draws itself. The latter is easy to test: axes, hits, labels, descriptions.
- **Exact values** appear at the pointer at once, not after the delay of a tooltip, and with the arrow keys. In
  right-to-left languages everything is mirrored, the time as well.
- **The map** has 32 or 64 squares in a row, whichever leaves them at least 9 units wide. A frame marks a
  connection.
- **Colours.** Take the accent colour of progress bars, not that of text. "Sent" is orange for cool accents and
  blue for warm ones, darker on light and lighter on dark ground; that holds for all nine accents of GNOME, also
  with colour blindness. Bars of downloads that do not run are grey.
- **Axes** end at 2 or 3 steps of 1, 2, 2.5 or 5. A limit belongs to the axis unless it is more than twice as high
  as the line. A graph starts with one minute and grows to two and five.
- **Undo** hides a removed download, pauses it, and tells the engine only after 7 seconds or when the app closes.
  With that, no question is left but for starting over, cancelling, and drives without a trash.
- **Errors** are matched by the words of the engine, and each leads to one to three buttons. The first one is also
  the button in the list. An engine message that nothing matches still offers to try again.
- **Draw together.** Progress, total speed and charts each caused a frame of their own at first. One frame for all
  of them, twice a second, made the new list cheaper than the old one without any chart.
- **Units stay with their numbers.** Use spaces that do not break, or "220.0" and "MB" end up on two lines.
- **A menu that is open must not depend on downloads.** On iPhone and iPad it is made anew when one of them changes
  its state, and swallows the tap. Leave such commands enabled instead, or give important ones a button.
- **Try it with** 360 units, text at 150 %, 5 TB, 0 B, names of 240 letters, 500 downloads and 3000 files, and ask
  a screen reader for the names of everything that has the focus. That found more than reading the code.
