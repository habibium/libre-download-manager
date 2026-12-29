# Torrents

Magnet links and `.torrent` files are downloads like all others: same list, same queue, same limits, same API.
The engine keeps the list, names, limits and state. A `TorrentClient` moves the data; `crates/ldm-torrent` is
ours, and `ldmd` and `ldm-ffi` plug it in through the Cargo feature `torrents`, which is on by default.

## An own client

`librqbit` 9.1.0 was the first candidate. What spoke against it, measured in December 2026:

| | librqbit | `ldm-torrent` |
|---|---|---|
| Added to the engine | 3.55 MB, 215 crates, a second HTTP stack and crypto library | see [Resource use](#resource-use) |
| Limit of a running torrent | cannot be changed, so no shares by priority | as for every download |
| Memory | lists of users and requests grow without bounds | everything has a bound |
| Resume | takes a piece with a wrong hash for right (`check_piece(…).is_err()`), and does not sync data before it claims it | syncs first, checks what looks different |
| Private torrents | only the first tracker | all of them |

Of the others, libtorrent-rasterbar is C++ with Boost and without maintained bindings, `cratetorrent` has been
silent since 2022, and `vortex` needs io_uring. The interface in `ldm-engine/src/torrent.rs` knows nothing of
our client, so that a library can still take its place; the tests of the engine use a third one that is fake.

## How it works

| Module | Role |
|---|---|
| `swarm` | One torrent: whom to call, whom to ask for what, whom to send something |
| `peer`, `wire` | A connection and its messages: BEP 3, 6, 9, 10, 11 |
| `picker` | The order of blocks: begun pieces, then the rarest; at the very end the same block from several users |
| `turn` | Whose turn it is to send a piece again that was wrong |
| `storage`, `disk` | Files, checks and the saved state |
| `discovery` | Trackers over HTTP and UDP (BEP 3, 12, 15, 23), DHT (BEP 5, 32), neighbours (BEP 14) |
| `network` | What all torrents share: port, DHT, connections. Exists only while one of them runs |
| `resolve` | The content behind a magnet link |

**Finding others.** Of each tier one working tracker is asked, all tiers at the same time. HTTP requests take
the transport of the engine, and with it the proxy in the settings. **Private** torrents only use their trackers: no DHT, no lists of users from others,
no calls into the own network, and nobody gets their content from us. A magnet link does not say whether its
torrent is private, so the search behind it tells nobody but the trackers about us, and if it is, everybody whom
no tracker has named is forgotten.

**More trackers.** With `extra_trackers`, public torrents also ask those in `tracker_lists`, each on its own, next to
theirs. The engine fetches these lists itself, once a day and only while a torrent runs, and keeps the last ones for
the next start. An empty answer or an error page does not replace a list; the next attempt follows an hour later. A
list may have 256 KB and 200 trackers, and all of them together count up to 40. Running torrents follow every change.
Private torrents never hear of them. Neither does the search behind a magnet link, as nobody knows yet whether it is
private.

**Choosing.** Eight users get something at a time, those who give the most first; one place goes to somebody by
chance and changes every 30 seconds. When the torrent is complete, those who take it the fastest come first.

**Wrong data.** A piece that does not match its hash comes from a single user from then on, first from one who
has sent something good before. If it is wrong again, that user is shut out. The turn passes to somebody else
after 10 seconds without a block, or after 10 seconds and half a second for every block, and up to half as much
again by chance. Whatever was sent in it is dropped, so nobody can hide among others.

| Such a piece is right in the end, as long as one honest user stays, because | |
|---|---|
| Every other turn goes to whoever has waited the longest | nobody is passed over for ever, not even in favour of those who come again and again |
| With every turn, a user has twice as much time | slow users get to the end as well. For the silence, 160 seconds are the most, as a connection ends if a block takes longer than 150 |
| After too much time, only somebody unknown or faster takes over | several slow users do not start over in turns |
| A user has one such piece at a time | the time for a second one does not run while they send the first |

Our own limits do not count as silence. Once the piece is right, it is compared with all that was sent for it
before, and whoever has sent something else is shut out, even if they never finished it. Nobody is shut out on
suspicion. Several users may share an address, so for those whom we call it is only the port that is banned,
until there are three liars behind the same address.

**Silence.** Whoever does not send for 30 seconds loses what they were asked for, and is asked again 10 seconds
later: with less than half a kilobyte per second, a block may still be on its way. At the end, when the same
block is asked for up to three times, a request counts for 10 seconds.

**Places.** Torrents that load something get up to 80 connections each, those that only send share the rest, at
least 10 each if there are enough. When another one begins to load, the others let go of whom they need least
within a second. A quarter of the places of a torrent is only for those whom we call, and one address (for IPv6,
the network with the first 64 bits) gets a fifth at most in each direction. When all places are taken and
somebody new comes, whoever has nothing and wants nothing gives way after 10 seconds, and everybody else after
90 seconds without any exchange, but never for somebody from an address with as many users.

## Files

- The top folder or the file gets a free name, such as `Name (1)`, before anything is written. All names in
  the torrent are cleaned like those of servers, paths with more than 700 bytes or 16 folders are cut, and two
  names that only differ in case get a number.
- A selected file is `<name>.part` until all of its pieces are checked and synced. Then it gets its name, while
  others are still loading.
- Pieces reach into neighbours that nobody wants. These parts are in one hidden file, `.unselected.part`, as
  long as the torrent runs, and never under the name of the file.
- Padding files of hybrid torrents never appear. Their indexes are left out, so a list may have gaps.
- A partial file is only created if there is none yet. If one is moved, deleted or replaced while it loads, the
  torrent fails, and the next attempt fetches it again. After an error no file gets its final name.
- A file is only gone if the system says that nothing has its name. After any other error, such as those of a
  drive that was unplugged, the torrent fails and the saved state stays as it is.
- Removing with `delete_file` deletes the files of the torrent and folders that are empty then. Without it,
  unfinished files go and finished ones stay. `cancel` deletes both, because it starts from zero.
- A finished file that somebody has edited is theirs and always stays. If only its time is another one, its
  content decides, and if that cannot be compared as a whole, it stays as well. The `.part` next to a finished
  file is not ours either.

## Surviving a crash

Every two seconds the files are synced, and only then the state says which pieces and blocks they hold, and
when each file was changed. It is also saved before anything is deleted that it claims, and before a partial
file takes the place of a finished one that is gone. The state is `<id>.resume` and the content `<id>.torrent`,
next to the record of the download.

| At the next start | What happens |
|---|---|
| Length and time of a file are the same | its pieces count at once |
| They are not, because somebody has changed an unfinished file or the engine was killed while it was written | all of its pieces are compared, wrong ones fetched again |
| Somebody has changed a finished file | it stays as it is and is not sent any more |
| A file is gone | it is fetched again |
| It cannot be looked at, or fails while it is compared | the torrent fails, and the state from before counts at the next attempt |
| The last run ended with an error before a file was synced | all of its pieces are compared |
| The state is gone or damaged | everything that is there is compared |

The same holds if a finished file changes while its neighbour is loading: the piece between them then takes its
part from others, and nobody is blamed for it.

While that takes a while, the state is `checking`.

## Nobody there

Without any data for three minutes, a torrent shows `retrying` with the reason and lets waiting downloads go
first. After `max_retries` such times in a row it fails, and can be retried by hand.

## Sending

A complete torrent is `seeding` and takes no place among the simultaneous downloads. It ends as `completed`

- when it has sent `seed_ratio` percent of its size,
- when nobody has wanted anything for **30 minutes**,
- or when the user pauses it.

Until then the engine keeps running, also across restarts. Outside of the hours for downloads nothing is sent, not
even what the user has fetched by hand, and the state stays `seeding`.

## Bounds

| | At most |
|---|---|
| Connections | 80 per torrent and 250 together; 40 and 80 on phones. See *Places* above |
| Known users | 2000 per torrent. New ones take the place of those who did not answer |
| Data waiting for the disk | 8 MB together |
| Requests of one user | 500 |
| Open files | 32 per torrent |
| `.torrent` file | 16 MB, a million values, 32 levels |
| Metadata from others | 16 MB, 32 MB for all who send it at once. If that is not enough, whoever holds the most gives way. 20 seconds without a part of it end the exchange, and it must not take longer than 20 seconds and one for every 16 KB |
| Messages that cost us much, such as lists of all pieces | 5 at once, then one in 10 seconds |
| DHT | 8 nodes per bucket, 256 torrents of others with 64 users each, 120 answers per second |

What is public is defined once, in `ldm-engine/src/net/address.rs`. Addresses that strangers name are only used
if they are public, or no closer to us than the stranger: a neighbour may name others in the same network, but
not this computer. A magnet link comes from a stranger, so users that it names (`x.pe`) have to be public.
Trackers in the own network must have the path `/announce` and nothing after it, over HTTP and UDP, and no
tracker can redirect us there.

Nothing that comes in may cause a panic, because the release profile aborts then. `crates/ldm-torrent/fuzz`
holds a fuzzer for everything that reads it, and for whole sequences: several users who lie, fall silent and
vanish, users with slow lines and bad manners who send pieces again, and everything that may happen to files,
with crashes in between. Every test run tries the same functions with random changes. Letting somebody go
concerns the others, who may have to go as well, so in `swarm` nobody goes in the middle of something else;
`follow_up` does that afterwards.

## Resource use

Measured on Linux x86-64 with the release profile:

| | Without | With |
|---|---|---|
| `ldmd` on disk | 2.83 MB | 3.53 MB |
| Memory while idle | 4 MB | 4 MB |
| Memory with a torrent and 80 connections | | 11 MB |

In the swarms of the Debian and Arch images it was as fast as libtorrent 2.1.3 a minute later, with as many
connections and a sixth of its memory: 158 MB against 143 MB in 45 seconds, and 156 MB against 139 MB from a
magnet link. Both probably used all that the line had.

## What is missing

| | In practice |
|---|---|
| Proxies | A proxy only covers trackers with `http` and `https`. Users, the DHT and trackers with `udp` are reached directly, and everybody there sees the address of this computer. A tracker behind a proxy cannot name users on this computer or in its network. With `socks5h`, a tracker whose address holds anything but `/announce` is left out, such as those of private communities: nobody could tell where its name leads |
| uTP (BEP 29) | Only TCP. Users behind a router without an open port can still call us if ours is open. libtorrent tries uTP first and reaches us four seconds later. A torrent competes with other traffic instead of stepping aside; set limits if that disturbs |
| Encryption (MSE) | Users who insist on it are out of reach: 6 of 59 and 4 of 64 who answered in two swarms. Providers that slow down BitTorrent recognise it |
| Version 2 (BEP 52) | Hybrid torrents work through their first version. Those with version 2 alone are refused, with that reason |
| Web seeds (BEP 19) | Ignored, so a torrent without users does not load even if a server has it |
| Several files first, or in order | Rare pieces come first in all selected files |
| Partial files under another name | If a finished file is deleted while another program has a file with the name of its partial one there, fetching it again takes that name |

## Try it

```sh
cargo test -p ldm-torrent                      # everything on this computer
make test-torrents PYTHON=venv/bin/python      # against libtorrent and librqbit, needs the libtorrent package
cargo run -p ldm-torrent --example offer       # two torrents on this computer, to try the apps with
cargo run -p ldm-torrent --example peer -- file.torrent folder --public    # in public, without the engine
```

`LDM_TORRENT_NODES` replaces the public nodes that lead into the DHT. An empty value keeps `ldmd` from talking
to anybody but trackers and the users that they name, which tests rely on.

## What the apps have to do

The API is in [protocol.md](protocol.md#torrents), the words and views in [design.md](design.md). An app that adds
torrents calls `torrent.inspect`, shows the files with check boxes, and then `download.add` with the same link
or content and with `files`. Nothing is fetched twice. The search behind a magnet link takes a few seconds, at
most two minutes, and ends when the client closes that connection; use one of its own.

To be opened for `magnet:` links and `.torrent` files, each app registers itself. **Ask the user before taking
over from another program**, or leave the choice to the system.

| | Registration | Arrives as |
|---|---|---|
| Linux | `MimeType` in the `.desktop` file, done. The desktop lets the user choose; the app may offer `xdg-mime default` | arguments of `ldm-gtk %U`: magnet links and `file://` addresses |
| Windows | In the installer, for the user: a ProgID with `shell\open\command`, `Capabilities\UrlAssociations` with `magnet`, `Capabilities\FileAssociations` with `.torrent`, and `RegisteredApplications`. Windows itself asks; open `ms-settings:defaultapps` | argument of the app, for a running one through its own activation |
| Mac | `CFBundleURLTypes` with `magnet` and the role Viewer; `CFBundleDocumentTypes` with `org.bittorrent.torrent`, imported in `UTImportedTypeDeclarations`, and `LSHandlerRank` Alternate. Becoming the default: `NSWorkspace.setDefaultApplication`, only after a click | `application(_:open:)` |
| iPhone, iPad | The same keys in the `Info.plist`. Torrents run only while the app is open: `hand_over` leaves them out, so say so in the row, as for files that cannot be resumed | `onOpenURL`; read the file while its access is open |
| Android | Intent filters with `VIEW` and `BROWSABLE` for the scheme `magnet`, and for `application/x-bittorrent` with `content`. The system asks. The service that keeps the app alive has to stay while a torrent is `seeding` | `Intent.getData()`; read the file through the `ContentResolver` |

All of them hand the content of a `.torrent` file over in Base64, as `torrent`. On phones, `upload_limit` and
`seed_ratio` deserve a place in the settings, since sending costs data and power. `hold` also stops sending.
