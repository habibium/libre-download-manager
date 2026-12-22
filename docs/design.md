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

Sentence case, or title case where the system does it that way. No exclamation marks, no small labels in
capitals above headings, and no text that only repeats what is visible.
