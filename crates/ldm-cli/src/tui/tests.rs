//! What the screens look like and what keys and clicks do, without a terminal or an engine.
//!
//! `UPDATE_SCREENS=1 cargo test -p ldm-cli` writes the files in `screens` anew.

use std::path::Path;
use std::time::{Duration, Instant};
use std::{env, fs};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ldm_ipc::protocol::error_code;
use ldm_ipc::types::DownloadState::{self, *};
use ldm_ipc::types::{
    AddRequest, Connection as Link, DownloadDetails, DownloadId, DownloadInfo, EngineEvent, EngineStatus,
    IfKnown, Kind, Link as FoundLink, LinkKind, MAP_CELLS, MediaFormat, MediaTool, MediaTools, PageLinks,
    Peer, Priority, QueueMove, Settings, Snapshot, Source as Server, SourceRole, SourceState, Stats,
    ToolOrigin, TorrentDetails, TorrentPreview, Traffic, WhenDone,
};
use ratatui_core::backend::TestBackend;
use ratatui_core::buffer::Buffer;
use ratatui_core::style::{Color, Modifier};
use ratatui_core::terminal::Terminal;

use super::app::{Answer, App, Command, Dialog, Dirty, Filter, Order, Split, Tab, ToolsAsk, View};
use super::canvas::Canvas;
use super::engine::Refusal;
use super::video::tests::{film, playlist};
use super::view;
use crate::look::tests::{ASCII, UNICODE};
use crate::look::{Glyphs, Look};
use crate::output::tests::{describe_again, info};
use crate::torrent::Source;
use crate::torrent::tests::file;

/// 23 December 2026, noon.
const NOW: u64 = 1_798_027_200;
const DAY: u64 = 86_400;
const GB: u64 = 1_000_000_000;
const MB: u64 = 1_000_000;

struct Screen {
    app: App,
    terminal: Terminal<TestBackend>,
    now: Instant,
}

impl Screen {
    fn new(look: Look, width: u16, height: u16) -> Self {
        let terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        Self { app: App::new(look, Vec::new()), terminal, now: Instant::now() }
    }

    fn with(look: Look, width: u16, height: u16, downloads: Vec<DownloadInfo>) -> Self {
        let mut screen = Self::new(look, width, height);
        let settings = Settings { download_dir: "/home/ada/Downloads".into(), ..Settings::default() };
        screen.app.snapshot(Snapshot { downloads, settings, ..Snapshot::default() });
        screen.draw();
        screen
    }

    fn draw(&mut self) -> &Buffer {
        let app = &mut self.app;
        self.terminal
            .draw(|frame| {
                let mut canvas = Canvas::new(frame.buffer_mut(), app.look);
                view::draw(app, &mut canvas, NOW);
                app.zones = std::mem::take(&mut canvas.zones);
                if let Some(cursor) = canvas.cursor {
                    frame.set_cursor_position(cursor);
                }
            })
            .unwrap();
        self.app.dirty = Dirty::No;
        self.terminal.backend().buffer()
    }

    fn lines(&mut self) -> Vec<String> {
        let buffer = self.draw();
        let width = usize::from(buffer.area.width);
        let row = |cells: &[ratatui_core::buffer::Cell]| {
            let mut line = String::new();
            let mut column = 0;
            while column < width {
                let symbol = cells[column].symbol();
                line.push_str(symbol);
                column += crate::output::width(symbol).max(1);
            }
            line.trim_end().to_owned()
        };
        buffer.content.chunks(width).map(row).collect()
    }

    fn text(&mut self) -> String {
        self.lines().join("\n")
    }

    /// Without the line breaks of messages.
    fn flowing(&mut self) -> String {
        self.text().split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn tick(&mut self) {
        self.now += Duration::from_secs(1);
        self.app.tick(self.now);
    }

    fn press(&mut self, code: KeyCode) {
        self.send(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn keys(&mut self, text: &str) {
        text.chars().for_each(|c| self.press(KeyCode::Char(c)));
    }

    /// Draws first, because clicks and pages depend on what is visible.
    fn send(&mut self, event: Event) {
        self.draw();
        self.app.terminal(vec![event], self.now);
        self.read_links();
    }

    /// The engine does this at once.
    fn read_links(&mut self) {
        while let Some(at) = self.app.orders.iter().position(|order| matches!(order, Order::ReadLinks(_))) {
            let Order::ReadLinks(lines) = self.app.orders.remove(at) else { unreachable!() };
            let found = lines.iter().map(|line| links_in(line)).collect();
            self.app.answer(Answer::LinksRead(lines, found), self.now);
        }
    }

    fn click(&mut self, text: &str) {
        let lines = self.lines();
        let found = lines.iter().enumerate().find_map(|(row, line)| Some((row, line.find(text)?)));
        let (row, index) = found.unwrap_or_else(|| panic!("no {text} in\n{}", lines.join("\n")));
        let column = crate::output::width(&lines[row][..index]) as u16;
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row as u16);
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.send(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }

    fn orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.app.orders)
    }

    fn commands(&mut self) -> Vec<Command> {
        let command = |order| if let Order::Call(command) = order { Some(command) } else { None };
        self.orders().into_iter().filter_map(command).collect()
    }

    fn style_of(&mut self, text: &str) -> (Color, Modifier) {
        let lines = self.lines();
        let (row, index) = lines
            .iter()
            .enumerate()
            .find_map(|(row, line)| Some((row, line.find(text)?)))
            .unwrap_or_else(|| panic!("no {text}"));
        let column = crate::output::width(&lines[row][..index]) as u16;
        let cell = &self.terminal.backend().buffer()[(column, row as u16)];
        (cell.fg, cell.modifier)
    }
}

/// The engine knows more about addresses; this is enough for a form.
fn links_in(line: &str) -> Vec<FoundLink> {
    if !line.contains("://") && !line.starts_with("magnet:") {
        return Vec::new();
    }
    let kind = match line {
        line if line.starts_with("magnet:") || line.ends_with(".torrent") => LinkKind::Torrent,
        line if line.contains("v.example/") => LinkKind::Media,
        line if line.ends_with(".html") => LinkKind::Page,
        _ => LinkKind::File,
    };
    let link = |url: String| FoundLink {
        filename: (kind == LinkKind::File).then(|| url.rsplit('/').next().unwrap().to_owned()),
        category: url.ends_with(".jpg").then(|| "picture".to_owned()),
        url,
        kind,
        ..FoundLink::default()
    };
    match line.split_once("[001-120]") {
        Some((start, end)) => (1..=120).map(|number| link(format!("{start}{number:03}{end}"))).collect(),
        None => vec![link(line.to_owned())],
    }
}

/// Compares with a file, which shows the screen as it is.
#[track_caller]
fn assert_screen(name: &str, screen: &mut Screen) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("src/tui/screens/{name}.txt"));
    let shown = format!("{}\n", screen.text());
    if env::var_os("UPDATE_SCREENS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, shown).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(shown == expected, "{name} is different now:\n{shown}\nexpected:\n{expected}");
}

fn download(
    id: DownloadId,
    name: &str,
    state: DownloadState,
    change: impl FnOnce(&mut DownloadInfo),
) -> DownloadInfo {
    let mut info = info(id, name, state, 0, None);
    info.url = format!("https://example.com/files/{id}");
    info.directory = "/home/ada/Downloads".into();
    info.created_at = NOW - 600;
    change(&mut info);
    describe_again(&mut info);
    info
}

/// One of every kind.
fn downloads() -> Vec<DownloadInfo> {
    vec![
        download(1, "holiday-2026.zip", Completed, |info| {
            (info.downloaded, info.total, info.verified) = (800 * MB, Some(800 * MB), true);
            info.finished_at = Some(NOW - 60);
        }),
        download(2, "missing-file.tar.gz", Failed, |_| {}),
        download(3, "lecture-07.mkv", Paused, |info| {
            (info.downloaded, info.total) = (450 * MB, Some(GB));
        }),
        download(4, "live-stream.ts", Downloading, |info| {
            (info.downloaded, info.speed, info.connections) = (35 * MB, 900_000, 1);
        }),
        download(5, "Alpine Images 3.23", Seeding, |info| {
            (info.downloaded, info.total, info.kind) = (3 * GB, Some(3 * GB), Kind::Torrent);
            (info.uploaded, info.upload_speed) = (1_200 * MB, 1_100_000);
        }),
        download(6, "debian-13.2.0-amd64-DVD-1.iso", Downloading, |info| {
            (info.downloaded, info.total, info.speed) = (1_100 * MB, Some(3_900 * MB), 9_100_000);
            (info.eta_seconds, info.connections, info.priority) = (Some(302), 8, Priority::Low);
        }),
        download(7, "ubuntu-26.04-desktop-amd64.iso", Downloading, |info| {
            (info.downloaded, info.total, info.speed) = (2_300 * MB, Some(3_700 * MB), 12_400_000);
            (info.eta_seconds, info.connections, info.priority) = (Some(113), 8, Priority::High);
            info.resumable = Some(true);
        }),
        download(8, "notes.pdf", Queued, |_| {}),
    ]
}

fn details(id: DownloadId) -> DownloadDetails {
    let mut map = vec![0; MAP_CELLS];
    for part in 0..4 {
        map[part * 64..part * 64 + 36].fill(100);
        map[part * 64 + 36] = 40;
    }
    let part = 925 * MB;
    let connection = |index: u64| Link {
        source: (index % 2) as u32,
        start: index * part,
        position: index * part + 530 * MB,
        end: (index + 1) * part,
        speed: 3 * MB,
    };
    let server = |host: &str, role, state, connections, speed, downloaded, note: Option<&str>| Server {
        host: host.into(),
        role,
        state,
        connections,
        speed,
        downloaded,
        note: note.map(str::to_owned),
    };
    DownloadDetails {
        id,
        map,
        speed_history: (0..200).map(|second| 8 * MB + second % 40 * 150_000).collect(),
        connections: (0..4).map(connection).collect(),
        sources: vec![
            server(
                "releases.ubuntu.com",
                SourceRole::Origin,
                SourceState::Active,
                2,
                7 * MB,
                1_300 * MB,
                None,
            ),
            server("ftp.example.org", SourceRole::Mirror, SourceState::Active, 2, 5_400_000, GB, None),
            server(
                "gh-proxy.com",
                SourceRole::Proxy,
                SourceState::Slow,
                0,
                0,
                3 * MB,
                Some("20 times slower than the others"),
            ),
            server(
                "mirror.example.net",
                SourceRole::Mirror,
                SourceState::Failed,
                0,
                0,
                0,
                Some("It has another version of the file"),
            ),
        ],
        average_speed: 10_100_000,
        peak_speed: 15 * MB,
        active_seconds: 227,
        checksum: Some("sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into()),
        ..DownloadDetails::default()
    }
}

fn torrent_details(id: DownloadId) -> DownloadDetails {
    let mut files = vec![
        file(0, "standard/alpine-3.23-x86_64.iso", 1_900 * MB),
        file(1, "standard/alpine-3.23-aarch64.iso", 1_100 * MB),
        file(2, "virt/alpine-virt-3.23.iso", 60 * MB),
        file(3, "README.txt", 4_000),
    ];
    files[1].selected = false;
    files[1].downloaded = 0;
    let peer = |address: &str, client: &str, speed, upload_speed, progress| Peer {
        address: address.into(),
        client: client.into(),
        speed,
        upload_speed,
        progress,
    };
    DownloadDetails {
        id,
        map: vec![100; MAP_CELLS],
        upload_history: (0..90).map(|second| second * 12_000).collect(),
        torrent: Some(TorrentDetails {
            info_hash: "c12fe1c06bba254a9dc9f519b335aa7c1367a88a".into(),
            files,
            peers: vec![
                peer("203.0.113.7:51413", "qBittorrent 5.1", 0, 900_000, 0.42),
                peer("[2001:db8::17]:6881", "Transmission 4.1", 0, 200_000, 0.913),
            ],
            known_peers: 37,
            trackers: vec!["https://tracker.example.org/announce".into()],
            piece_length: 1 << 20,
            pieces: 2920,
            is_private: false,
        }),
        ..DownloadDetails::default()
    }
}

fn stats() -> Stats {
    let hours = (0..31).rev().filter(|day| day % 9 != 4);
    let traffic = |day: u64| Traffic {
        hour: NOW - day * DAY,
        downloaded: (day * 7 % 11 + 1) * GB,
        uploaded: day % 3 * 400 * MB,
        files: (day % 4 + 1) as u32,
    };
    Stats {
        speed: 22_400_000,
        upload_speed: 1_100_000,
        speed_history: (0..300).map(|second| 15 * MB + second * 25_000).collect(),
        upload_history: (0..300).map(|second| second * 3_500).collect(),
        hours: hours.map(traffic).collect(),
        total_downloaded: 1_234 * GB,
        total_uploaded: 310 * GB,
        total_files: 412,
        free_space: Some(44 * GB),
    }
}

fn full(look: Look, width: u16, height: u16) -> Screen {
    let mut screen = Screen::with(look, width, height, downloads());
    screen.app.select(7);
    screen.app.answer(Answer::Stats(Ok(stats())), screen.now);
    screen.app.answer(Answer::Details(7, Ok(Box::new(details(7)))), screen.now);
    screen
}

fn seeding(width: u16, height: u16) -> Screen {
    let mut screen = full(UNICODE, width, height);
    screen.app.select(5);
    screen.app.answer(Answer::Details(5, Ok(Box::new(torrent_details(5)))), screen.now);
    screen
}

// Screens

#[test]
fn list_in_every_size() {
    for (width, height) in [(40, 8), (60, 15), (80, 24), (120, 30), (200, 50)] {
        assert_screen(&format!("list-{width}x{height}"), &mut full(UNICODE, width, height));
    }
    // A window that is high rather than wide has the details below the list.
    assert_screen("list-80x50", &mut full(UNICODE, 80, 50));
}

#[test]
fn plain_terminals_and_the_console() {
    assert_screen("list-ascii", &mut full(ASCII, 120, 30));
    let console = Look { glyphs: Glyphs::Console, color: true, attributes: true };
    assert_screen("list-console", &mut full(console, 120, 30));
    let mut screen = full(ASCII, 80, 24);
    assert!(screen.text().is_ascii());
    for key in ['s', '?', 'a'] {
        screen.press(KeyCode::Char(key));
        assert!(screen.text().is_ascii(), "{}", screen.text());
        screen.press(KeyCode::Esc);
        screen.press(KeyCode::Esc);
    }
}

#[test]
fn details_have_a_page_of_their_own_in_a_small_window() {
    let mut screen = full(UNICODE, 60, 15);
    screen.press(KeyCode::Enter);
    assert_screen("details-60x15", &mut screen);
    screen.press(KeyCode::End);
    assert_screen("details-60x15-end", &mut screen);
    screen.press(KeyCode::Esc);
    assert!(screen.text().contains("notes.pdf"));
}

#[test]
fn files_and_peers_of_a_torrent() {
    let mut screen = seeding(80, 24);
    screen.press(KeyCode::Enter);
    assert_screen("torrent-overview", &mut screen);
    screen.press(KeyCode::Right);
    screen.press(KeyCode::Down);
    assert_screen("torrent-files", &mut screen);
    screen.press(KeyCode::Right);
    assert_screen("torrent-peers", &mut screen);
}

#[test]
fn statistics_in_every_size() {
    for (width, height) in [(60, 15), (80, 44), (160, 30)] {
        let mut screen = full(UNICODE, width, height);
        screen.press(KeyCode::Char('s'));
        assert_screen(&format!("statistics-{width}x{height}"), &mut screen);
    }
}

#[test]
fn too_little_space_is_announced() {
    let mut screen = full(UNICODE, 100, 40);
    screen.app.answer(Answer::Stats(Ok(Stats { free_space: Some(GB), ..stats() })), screen.now);
    assert!(screen.lines()[1].contains("3.8 GB too little free space"), "{}", screen.text());
    screen.press(KeyCode::Char('s'));
    screen.press(KeyCode::End);
    let text = screen.text();
    assert!(text.contains("The list needs 4.8 GB, that is 3.8 GB too much."), "{text}");
}

#[test]
fn dialogs() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('d'));
    assert_screen("remove", &mut screen);
    screen.press(KeyCode::Esc);
    screen.press(KeyCode::Char('?'));
    assert_screen("help", &mut screen);
    screen.press(KeyCode::Esc);
    screen.press(KeyCode::Char('l'));
    assert_screen("limit", &mut screen);
}

#[test]
fn an_empty_list_says_how_to_begin() {
    let mut screen = Screen::new(UNICODE, 60, 15);
    assert!(screen.text().contains("Starting the download engine…"));
    let mut screen = Screen::with(UNICODE, 60, 15, Vec::new());
    assert_screen("empty", &mut screen);
}

#[test]
fn a_tiny_window_asks_for_more() {
    assert!(full(UNICODE, 30, 5).flowing().contains("at least 40"));
    // Nothing may panic, whatever the size.
    for width in [1, 2, 9, 39, 40, 41, 57, 58, 69, 70, 82, 112, 113] {
        for height in [1, 2, 3, 7, 8, 9, 13, 24, 36] {
            let mut screen = full(UNICODE, width, height);
            for code in [KeyCode::Enter, KeyCode::Esc, KeyCode::Char('a'), KeyCode::Tab, KeyCode::Esc] {
                screen.press(code);
                screen.draw();
            }
            for key in "s?qdn".chars() {
                screen.press(KeyCode::Char(key));
                screen.draw();
            }
        }
    }
}

#[test]
fn hostile_names_keep_the_layout() {
    let names = [
        "a\x1b[2J\x1b]0;owned\x07\nb.iso",
        "שלום עולם 62 של 2026.iso",
        "العربية مع أرقام ١٢٣.zip",
        "日本語のとても長いファイル名のアーカイブ.tar.gz",
        "👨\u{200d}👩\u{200d}👧\u{200d}👦 family 🇩🇪 ☕\u{fe0f}.png",
        &format!("Z{}algo.txt", "\u{301}\u{302}\u{303}".repeat(60)),
        "বাংলা naïve ☕.zip",
        "\u{202e}gpj.exe",
        "",
    ];
    let running = |(index, name): (usize, &&str)| {
        download(index as u64 + 1, name, Downloading, |info| {
            (info.downloaded, info.total, info.speed) = (62, Some(100), 1_000_000);
            info.eta_seconds = Some(5);
        })
    };
    let list: Vec<_> = names.iter().enumerate().map(running).collect();
    for width in [40, 60, 80, 140] {
        let mut screen = Screen::with(UNICODE, width, 24, list.clone());
        let rows: Vec<String> = screen.lines().into_iter().filter(|line| line.contains("62%")).collect();
        assert!(rows.len() >= names.len(), "{}", screen.text());
        for row in &rows[..names.len()] {
            assert!(!row.contains(char::is_control), "{row:?}");
        }
        // Every percentage starts in the same column.
        let buffer = screen.terminal.backend().buffer().clone();
        let column = |row: u16| {
            (0..width).find(|x| (0..3).all(|i| buffer[(x + i, row)].symbol() == ["6", "2", "%"][i as usize]))
        };
        let columns: Vec<_> = (3..3 + names.len() as u16).map(column).collect();
        assert!(columns.iter().all(|column| column.is_some() && *column == columns[0]), "{columns:?}");
    }
}

#[test]
fn colour_is_never_the_only_sign() {
    let mut screen = full(UNICODE, 120, 30);
    assert_eq!(screen.style_of("✗"), (Color::Red, Modifier::empty()));
    assert_eq!(screen.style_of("✓"), (Color::Green, Modifier::empty()));
    let (_, selected) = full(UNICODE, 80, 24).style_of("ubuntu-26.04-desktop-amd64.iso");
    assert_eq!(selected, Modifier::BOLD | Modifier::REVERSED);
    let mut plain = full(Look { color: false, ..UNICODE }, 120, 30);
    assert_eq!(plain.lines(), screen.lines());
    let buffer = plain.draw();
    assert!(buffer.content.iter().all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset));
}

// Keys and clicks

#[test]
fn moving_through_the_list() {
    let mut screen = full(UNICODE, 80, 24);
    let mut selected = |code| {
        screen.press(code);
        screen.app.selected.unwrap()
    };
    assert_eq!(selected(KeyCode::Up), 8);
    assert_eq!(selected(KeyCode::Up), 8);
    assert_eq!(selected(KeyCode::Char('j')), 7);
    assert_eq!(selected(KeyCode::End), 1);
    assert_eq!(selected(KeyCode::Down), 1);
    assert_eq!(selected(KeyCode::Char('g')), 8);
    assert_eq!(selected(KeyCode::PageDown), 1);
    assert_eq!(selected(KeyCode::Char('k')), 2);
}

#[test]
fn a_long_list_scrolls_with_the_selection() {
    let list = (1..=100).map(|id| download(id, &format!("file-{id}"), Paused, |_| {})).collect();
    let mut screen = Screen::with(UNICODE, 60, 15, list);
    assert!(screen.text().contains("file-100"));
    screen.press(KeyCode::End);
    assert!(screen.lines()[13].contains("file-1 "), "{}", screen.text());
    for _ in 0..5 {
        screen.press(KeyCode::Up);
    }
    assert!(screen.lines()[8].starts_with('▌'), "{}", screen.text());
    screen.mouse(MouseEventKind::ScrollUp, 5, 5);
    assert_eq!(screen.app.selected, Some(9));
}

#[test]
fn space_does_what_fits_the_state() {
    let mut screen = full(UNICODE, 80, 24);
    for (id, expected) in [
        (7, Some(Command::Pause(7))),
        (3, Some(Command::Resume(3))),
        (2, Some(Command::Resume(2))),
        (5, Some(Command::Pause(5))),
        (1, None),
    ] {
        screen.app.select(id);
        screen.press(KeyCode::Char(' '));
        assert_eq!(screen.commands().pop(), expected);
    }
    assert!(screen.text().contains("This download is complete"));
}

#[test]
fn priorities_go_up_and_down() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('+'));
    assert_eq!(screen.commands(), []);
    screen.press(KeyCode::Char('-'));
    assert_eq!(screen.commands(), [Command::SetPriority(7, Priority::Normal)]);
    screen.app.select(6);
    screen.press(KeyCode::Char('='));
    assert_eq!(screen.commands(), [Command::SetPriority(6, Priority::Normal)]);
    screen.app.select(1);
    screen.press(KeyCode::Char('+'));
    assert_eq!(screen.commands(), []);
}

#[test]
fn removing_asks_first() {
    let mut screen = full(UNICODE, 80, 24);
    // An unfinished one loses data, so Enter keeps it.
    screen.press(KeyCode::Char('d'));
    screen.press(KeyCode::Enter);
    assert_eq!(screen.commands(), []);
    screen.keys("dy");
    assert_eq!(screen.commands(), [Command::Remove { id: 7, delete_file: false }]);

    screen.app.select(1);
    screen.press(KeyCode::Delete);
    screen.press(KeyCode::Enter);
    assert_eq!(screen.commands(), [Command::Remove { id: 1, delete_file: false }]);
    screen.press(KeyCode::Char('d'));
    screen.click("[ Remove and delete file ]");
    assert_eq!(screen.commands(), [Command::Remove { id: 1, delete_file: true }]);
    screen.press(KeyCode::Char('d'));
    screen.press(KeyCode::Esc);
    screen.keys("dn");
    assert_eq!(screen.commands(), []);
}

#[test]
fn the_selection_moves_on_when_its_download_disappears() {
    let mut screen = full(UNICODE, 80, 24);
    screen.app.event(EngineEvent::Removed(7));
    assert_eq!(screen.app.selected, Some(6));
    for id in [1, 2, 3, 4, 5, 6, 8] {
        screen.app.event(EngineEvent::Removed(id));
        screen.draw();
    }
    assert_eq!(screen.app.selected, None);
    assert!(screen.text().contains("No downloads"));
}

#[test]
fn searching_and_filtering() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('/'));
    screen.keys("ISO");
    assert_eq!(screen.app.visible().len(), 2);
    // Letters are text now, not commands.
    screen.keys("q");
    assert!(screen.orders().iter().all(|order| *order != Order::Quit));
    assert!(screen.text().contains("Nothing found for “ISOq”"));
    screen.press(KeyCode::Backspace);
    screen.press(KeyCode::Enter);
    assert_eq!(screen.app.visible().len(), 2);
    screen.press(KeyCode::Esc);
    assert_eq!(screen.app.visible().len(), 8);

    screen.press(KeyCode::Char('f'));
    assert!(screen.app.visible().iter().all(|info| !info.state.is_finished()));
    screen.click("Finished 2");
    assert_eq!(screen.app.filter, Filter::Finished);
    assert_eq!(screen.app.visible().len(), 2);
    screen.press(KeyCode::Esc);
    assert_eq!(screen.app.filter, Filter::All);
}

#[test]
fn the_mouse_reaches_everything() {
    let mut screen = full(UNICODE, 80, 24);
    screen.click("lecture-07.mkv");
    assert_eq!(screen.app.selected, Some(3));
    assert!(!screen.app.in_details);
    screen.click("lecture-07.mkv");
    assert!(screen.app.in_details, "a double click opens the details");
    screen.click("Esc Back");
    assert!(!screen.app.in_details);
    screen.click("Statistics");
    assert_eq!(screen.app.view, View::Statistics);
    screen.click("Downloads");
    screen.click("Space Resume");
    assert_eq!(screen.commands(), [Command::Resume(3)]);
    screen.click("a Add");
    screen.keys("https://e.com/1");
    screen.click("Alt+Enter New line");
    screen.keys("https://e.com/2");
    let lines = screen.lines();
    let first = lines.iter().position(|line| line.contains("https://e.com/1")).unwrap();
    assert!(lines[first + 1].contains("https://e.com/2"), "{}", screen.text());
    screen.click("[ Cancel ]");
    assert!(screen.app.dialog.is_none());
}

#[test]
fn details_follow_the_selection_and_are_asked_for_once_a_second() {
    let mut screen = Screen::with(UNICODE, 120, 30, downloads());
    assert_eq!(screen.app.split, Split::Side);
    screen.app.select(7);
    screen.tick();
    let orders = screen.orders();
    assert!(orders.contains(&Order::Details(7)) && orders.contains(&Order::Stats), "{orders:?}");
    // Not again before there is an answer.
    screen.tick();
    assert_eq!(screen.orders(), []);
    screen.app.answer(Answer::Details(7, Ok(Box::new(details(7)))), screen.now);
    screen.app.answer(Answer::Stats(Ok(stats())), screen.now);
    screen.tick();
    assert_eq!(screen.orders(), [Order::Details(7), Order::Stats]);

    // An answer about the one before is too late, and what does not move is asked for once.
    screen.press(KeyCode::End);
    screen.app.answer(Answer::Details(7, Ok(Box::new(details(7)))), screen.now);
    assert!(screen.app.current_details().is_none());
    screen.app.answer(Answer::Stats(Err(String::new())), screen.now);
    screen.app.tick(screen.now);
    assert!(screen.orders().contains(&Order::Details(1)));
    screen.app.answer(Answer::Details(1, Ok(Box::new(details(1)))), screen.now);
    screen.tick();
    assert_eq!(screen.orders(), [Order::Stats]);
}

#[test]
fn a_failing_question_is_not_repeated_at_once() {
    let mut screen = Screen::with(UNICODE, 120, 30, downloads());
    screen.app.tick(screen.now);
    screen.orders();
    let id = screen.app.selected.unwrap();
    screen.app.answer(Answer::Details(id, Err("no".into())), screen.now);
    let next = screen.app.tick(screen.now).unwrap();
    assert!(next > screen.now);
    assert_eq!(screen.orders(), []);
}

#[test]
fn nothing_wakes_an_idle_screen() {
    let idle = downloads().into_iter().filter(|info| info.state.is_finished()).collect();
    let mut screen = Screen::with(UNICODE, 80, 24, idle);
    assert_eq!(screen.app.tick(screen.now), None);
    assert_eq!(screen.orders(), []);
    assert_eq!(screen.app.dirty, Dirty::No);
}

#[test]
fn files_of_a_torrent_are_chosen_in_the_details() {
    let mut screen = seeding(80, 24);
    screen.press(KeyCode::Enter);
    screen.press(KeyCode::Right);
    assert_eq!(screen.app.tab, Tab::Files);
    // The first row is the folder with one of its two files.
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Char(' '));
    assert_eq!(screen.commands(), [Command::SelectFiles(5, vec![0, 1, 2, 3])]);
    screen.click("alpine-virt");
    assert_eq!(screen.commands(), [Command::SelectFiles(5, vec![0, 1, 3])]);
    screen.keys("*");
    assert_eq!(screen.commands(), [Command::SelectFiles(5, vec![0, 1, 2, 3])]);
    screen.keys("*");
    assert_eq!(screen.commands(), []);
    assert!(screen.text().contains("At least one file has to stay chosen"));
}

// The engine

#[test]
fn a_stopped_or_lost_engine_is_explained() {
    let mut screen = full(UNICODE, 80, 24);
    screen.app.stopped();
    assert_screen("stopped", &mut screen);
    screen.press(KeyCode::Char('r'));
    assert!(screen.orders().contains(&Order::Reconnect));
    assert!(screen.text().contains("Starting the download engine…"));
    screen.app.lost("Reconnecting to the download engine…".into());
    assert!(screen.text().contains("Reconnecting to the download engine…"));
    let settings = Settings::default();
    screen.app.snapshot(Snapshot { downloads: downloads(), settings, ..Snapshot::default() });
    assert!(!screen.text().contains("Reconnecting"));
    assert_eq!(screen.app.selected, Some(7), "the selection survives");

    let mut screen = Screen::new(UNICODE, 60, 15);
    screen.app.lost("Cannot start the download engine: ldmd: not found".into());
    let text = screen.flowing();
    assert!(
        text.contains("Cannot reach the download engine") && text.contains("Press r to try again."),
        "{text}"
    );
}

#[test]
fn errors_of_commands_are_shown_for_a_while() {
    let mut screen = full(UNICODE, 80, 24);
    screen.app.answer(Answer::Done(Some("It cannot be paused now".into())), screen.now);
    assert!(screen.lines()[23].contains("✗ It cannot be paused now"));
    screen.now += Duration::from_secs(7);
    screen.tick();
    assert!(screen.lines()[23].contains("Enter Details"));
}

#[test]
fn quitting_and_stopping() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('q'));
    assert_eq!(screen.orders(), [Order::Quit]);
    for (key, order) in [('c', Order::Quit), ('z', Order::Suspend), ('l', Order::Redraw)] {
        // Also while something is being typed.
        screen.press(KeyCode::Char('a'));
        screen.send(Event::Key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL)));
        assert_eq!(screen.orders(), [order]);
        screen.press(KeyCode::Esc);
    }
}

// Adding

fn requests(screen: &mut Screen) -> Vec<AddRequest> {
    let request = |order| if let Order::Add(request) = order { Some(*request) } else { None };
    screen.orders().into_iter().filter_map(request).collect()
}

#[test]
fn adding_a_link() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('a'));
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Type or paste a link first."));
    screen.keys("https://example.com/new.iso");
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Tab);
    screen.keys("better.iso");
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Right);
    assert_screen("add", &mut screen);
    screen.press(KeyCode::Enter);
    let expected = AddRequest {
        filename: Some("better.iso".into()),
        priority: Priority::High,
        if_known: IfKnown::Refuse,
        ..AddRequest::new("https://example.com/new.iso")
    };
    assert_eq!(requests(&mut screen), [expected]);
    assert!(screen.text().contains("Adding…"));

    let added = download(9, "better.iso", Queued, |_| {});
    screen.app.answer(Answer::Added(Ok(Box::new(added.clone()))), screen.now);
    assert!(screen.app.dialog.is_none());
    assert!(screen.text().contains("Added better.iso"));
    screen.app.event(EngineEvent::Added(added));
    assert_eq!(screen.app.selected, Some(9), "the new one is selected once it is there");
}

#[test]
fn every_option_reaches_the_engine() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('a'));
    screen.keys("https://example.com/new.iso");
    screen.click("More options");
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Backspace);
    screen.keys("99");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Connections go from 1 to 32."), "{}", screen.text());
    screen.press(KeyCode::Backspace);
    screen.press(KeyCode::Tab);
    screen.keys("1.5M");
    screen.press(KeyCode::Tab);
    screen.keys(&"ab".repeat(32));
    screen.press(KeyCode::Tab);
    screen.keys("https://a.example/x https://b.example/x");
    screen.press(KeyCode::Tab);
    screen.keys("tomorrow");
    screen.press(KeyCode::Tab);
    screen.keys("Systems");
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Char(' '));
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Char(' '));
    assert_screen("add-options", &mut screen);
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("'tomorrow' is not a time."), "{}", screen.text());
    (0..8).for_each(|_| screen.press(KeyCode::Backspace));
    screen.keys("+2h");
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!((request.connections, request.speed_limit), (Some(9), 1_500_000));
    assert_eq!(request.checksum, Some(format!("sha256:{}", "ab".repeat(32))));
    assert_eq!(request.mirrors, ["https://a.example/x", "https://b.example/x"]);
    assert!(request.start_paused && request.start_at.is_some());
    assert_eq!((request.unpack, request.folder.as_deref()), (Some(true), Some("Systems")));
}

#[test]
fn several_links_are_added_one_after_the_other() {
    let mut screen = full(UNICODE, 80, 24);
    screen.send(Event::Paste(
        "see https://e.com/1 and\nhttps://e.com/2\r\nhttps://e.com/3 https://e.com/1".into(),
    ));
    let text = screen.text();
    assert!(text.contains("https://e.com/3") && !text.contains("File name"), "{text}");
    screen.press(KeyCode::Enter);
    for id in 9..=11 {
        assert_eq!(requests(&mut screen).len(), 1);
        let answer = match id {
            10 => Err("Unsupported address".into()),
            id => Ok(Box::new(download(id, "x", Queued, |_| {}))),
        };
        screen.app.answer(Answer::Added(answer), screen.now);
    }
    screen.read_links();
    // What failed stays, with the reason.
    assert_screen("add-failed", &mut screen);
    assert!(screen.text().contains("1 of 3 links could not be added:"));
    screen.press(KeyCode::Esc);
}

#[test]
fn closing_the_form_stops_adding() {
    let mut screen = full(UNICODE, 80, 24);
    screen.send(Event::Paste("https://e.com/1\nhttps://e.com/2".into()));
    screen.press(KeyCode::Enter);
    assert_eq!(requests(&mut screen).len(), 1);
    screen.press(KeyCode::Esc);
    screen.app.answer(Answer::Added(Err("Unsupported address".into())), screen.now);
    assert_eq!(requests(&mut screen).len(), 0);
    assert!(screen.lines()[23].contains("Unsupported address"));
}

#[test]
fn links_typed_by_a_paste_without_marks_are_recognised() {
    let keys = |text: &str| -> Vec<Event> {
        let code = |c| if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        text.chars().map(|c| Event::Key(KeyEvent::new(code(c), KeyModifiers::NONE))).collect()
    };
    let mut screen = full(UNICODE, 80, 24);
    screen.app.terminal(keys("https://e.com/q\nhttps://e.com/d\n"), screen.now);
    screen.read_links();
    assert!(matches!(screen.app.dialog, Some(Dialog::Add(_))));
    assert!(requests(&mut screen).is_empty(), "nothing is added unasked");
    assert!(screen.text().contains("https://e.com/d"));
    // Fast typing stays what it is.
    let mut screen = full(UNICODE, 80, 24);
    screen.app.terminal(keys("kkkkkkkkkkkk"), screen.now);
    assert_eq!(screen.app.selected, Some(8));
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('a'));
    screen.app.terminal(keys("https://e.com/q\n"), screen.now);
    screen.read_links();
    assert_eq!(requests(&mut screen).len(), 1, "Enter in the form means Enter");
}

#[test]
fn links_from_the_command_line_wait_for_the_engine() {
    let mut screen = Screen::new(UNICODE, 80, 24);
    screen.app = App::new(UNICODE, vec!["https://e.com/1".into()]);
    screen.draw();
    assert!(screen.app.dialog.is_none());
    screen.app.snapshot(Snapshot::default());
    assert!(screen.text().contains("https://e.com/1"));
}

#[test]
fn files_of_a_new_torrent_are_chosen_first() {
    const MAGNET: &str = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
    let mut screen = full(UNICODE, 80, 24);
    screen.send(Event::Paste(MAGNET.into()));
    screen.press(KeyCode::Enter);
    let orders = screen.orders();
    assert!(orders.contains(&Order::Inspect(1, Source::Link(MAGNET.into()))), "{orders:?}");
    assert_screen("choose-waiting", &mut screen);

    let preview = TorrentPreview {
        name: "Alpine Images 3.23".into(),
        info_hash: "c12f".into(),
        total: 3_060 * MB,
        files: torrent_details(5).torrent.unwrap().files,
    };
    screen.app.answer(Answer::Inspected(1, Ok(preview.clone())), screen.now);
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Char(' '));
    assert_screen("choose-files", &mut screen);
    screen.keys("*");
    screen.keys("*");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Choose at least one file."));
    screen.press(KeyCode::Home);
    screen.press(KeyCode::Char(' '));
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!((request.url.as_str(), request.files), (MAGNET, Some(vec![3])));
}

#[test]
fn an_engine_without_torrents_is_no_dead_end() {
    let mut screen = full(UNICODE, 80, 24);
    screen.send(Event::Paste("https://e.com/a.torrent".into()));
    screen.press(KeyCode::Enter);
    screen.app.answer(Answer::Inspected(7, Err("of an earlier question".into())), screen.now);
    assert!(screen.text().contains("Fetching the list of files"));
    screen.app.answer(Answer::Inspected(1, Err("The download engine cannot do this".into())), screen.now);
    let text = screen.text();
    assert!(
        text.contains("The list of files cannot be shown") && text.contains("Enter Add all of it"),
        "{text}"
    );
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!((request.url.as_str(), request.files), ("https://e.com/a.torrent", None));
}

#[test]
fn a_limit_is_checked() {
    let mut screen = full(UNICODE, 80, 24);
    screen.press(KeyCode::Char('l'));
    screen.keys("fast");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Type a speed such as 500k or 1.5M."));
    (0..4).for_each(|_| screen.press(KeyCode::Backspace));
    screen.keys("2M");
    screen.press(KeyCode::Enter);
    assert_eq!(screen.commands(), [Command::SetLimit(7, 2_000_000)]);
}

// Links, videos and plans

/// With categories, plans and what else came later.
fn varied() -> Vec<DownloadInfo> {
    let of = |category: &str| Some(category.to_owned());
    vec![
        download(1, "photos.zip", Completed, |info| {
            (info.downloaded, info.total, info.category) = (80 * MB, Some(80 * MB), of("archive"));
        }),
        download(2, "icons.zip", Completed, |info| {
            (info.downloaded, info.total, info.category) = (8 * MB, Some(8 * MB), of("archive"));
            info.unpacked = Some("/home/ada/Downloads/icons".into());
        }),
        download(3, "invoices.pdf", Failed, |info| {
            (info.category, info.needs_new_link) = (of("document"), true);
            info.page = Some("https://accounts.example.org/list".into());
        }),
        download(4, "watch", Completed, |info| {
            (info.downloaded, info.total, info.is_page) = (61_000, Some(61_000), true);
        }),
        download(5, "film.mkv", Processing, |info| {
            (info.downloaded, info.total, info.kind) = (260 * MB, Some(260 * MB), Kind::Media);
            info.category = of("video");
        }),
        download(6, "nightly.img", Queued, |info| info.start_at = Some(NOW + 6 * 3600)),
        download(7, "talk.mp4", Queued, |info| info.category = of("video")),
    ]
}

fn planned(screen: &mut Screen, status: EngineStatus) {
    screen.app.event(EngineEvent::Status(status));
}

#[test]
fn categories_filter_the_list() {
    let mut screen = Screen::with(UNICODE, 100, 30, varied());
    assert!(screen.lines()[1].contains("│ Videos 2   Documents 1   Archives 2"), "{}", screen.text());
    screen.click("Archives 2");
    assert_eq!(screen.app.visible().len(), 2);
    screen.click("Archives 2");
    assert_eq!(screen.app.visible().len(), 7);
    screen.keys("t");
    let names: Vec<&str> = screen.app.visible().iter().map(|info| info.filename.as_str()).collect();
    assert_eq!(names, ["talk.mp4", "film.mkv"]);
    screen.keys("ff");
    assert!(screen.text().contains("Nothing of this type here"), "{}", screen.text());
    screen.press(KeyCode::Esc);
    screen.press(KeyCode::Esc);
    assert_eq!((screen.app.visible().len(), screen.app.filter), (7, Filter::All));

    let mut screen = Screen::with(UNICODE, 60, 15, varied());
    assert!(screen.lines()[1].contains("│ t Type"), "{}", screen.text());
    screen.click("t Type");
    assert!(screen.lines()[1].contains("│ Videos 2"), "{}", screen.text());
    screen.keys("ttt");
    assert_eq!(screen.app.category, None, "after the last one come all of them");
}

#[test]
fn plans_are_announced_above_the_list() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    planned(
        &mut screen,
        EngineStatus {
            waits_until: Some(NOW + 3 * 3600),
            is_slow: true,
            when_done: WhenDone::Sleep,
            when_done_at: None,
        },
    );
    screen.app.settings.as_mut().unwrap().slow_now = true;
    assert_screen("plans", &mut screen);
    screen.click("S Switch off");
    let commands = screen.commands();
    assert!(
        matches!(&commands[..], [Command::Update(patch)] if patch.slow_now == Some(false)),
        "{commands:?}"
    );

    planned(
        &mut screen,
        EngineStatus {
            when_done: WhenDone::ShutDown,
            when_done_at: Some(NOW + 43),
            ..EngineStatus::default()
        },
    );
    assert!(screen.lines()[1].contains("Shuts down in 43 seconds"), "{}", screen.text());
    // The seconds go on without anything else happening.
    screen.app.tick(screen.now);
    screen.draw();
    let next = screen.app.tick(screen.now).unwrap();
    assert!(next <= screen.now + Duration::from_secs(1));
    screen.app.tick(next);
    assert_eq!(screen.app.dirty, Dirty::Now);
    screen.keys("w");
    assert_eq!(screen.commands(), [Command::WhenDone(WhenDone::Nothing)]);
}

#[test]
fn a_small_window_shows_the_most_urgent_plan() {
    let mut screen = Screen::with(UNICODE, 60, 15, varied());
    planned(
        &mut screen,
        EngineStatus {
            waits_until: Some(NOW + 3600),
            when_done: WhenDone::Sleep,
            when_done_at: Some(NOW + 1),
            ..EngineStatus::default()
        },
    );
    let text = screen.text();
    assert!(text.contains("Goes to sleep in 1 second") && !text.contains("wait until"), "{text}");
}

#[test]
fn every_download_offers_what_helps() {
    let mut screen = Screen::with(UNICODE, 100, 30, varied());
    let mut commands = |id, keys: &str| {
        screen.app.select(id);
        screen.keys(keys);
        screen.commands()
    };
    assert_eq!(commands(1, "u"), [Command::Unpack(1)]);
    assert_eq!(commands(3, "b"), [Command::AwaitLink(3, true)]);
    assert_eq!(commands(6, "!"), [Command::Resume(6)]);
    assert_eq!(commands(7, "!"), [], "it only waits for a place");
    assert_eq!(
        commands(7, "<>"),
        [Command::Queue(7, QueueMove::Earlier), Command::Queue(7, QueueMove::Later)]
    );
    assert_eq!(commands(5, "<"), []);

    screen.app.select(3);
    screen.keys("b");
    assert!(screen.orders().contains(&Order::Browse("https://accounts.example.org/list".into())));
    let waiting =
        download(3, "invoices.pdf", Failed, |info| (info.needs_new_link, info.awaits_link) = (true, true));
    screen.app.event(EngineEvent::Updated(waiting));
    assert!(screen.text().contains("Click the download in the browser"), "{}", screen.text());
    screen.keys("b");
    assert_eq!(screen.commands(), [Command::AwaitLink(3, false)]);

    screen.app.select(2);
    screen.keys("uo");
    let places = |paths: &[&str]| Order::Open(paths.iter().map(Into::into).collect());
    let orders = screen.orders();
    assert!(orders.contains(&places(&["/home/ada/Downloads/icons"])), "{orders:?}");
    let archive = "/home/ada/Downloads/icons.zip";
    assert!(orders.contains(&places(&[archive, "/home/ada/Downloads/icons"])), "{orders:?}");
}

#[test]
fn a_page_of_a_page_only_is_opened_in_the_browser() {
    let hostile = download(3, "a.pdf", Failed, |info| {
        (info.needs_new_link, info.page) = (true, Some("file:///home/ada/.bashrc".into()));
    });
    let mut screen = Screen::with(UNICODE, 80, 24, vec![hostile]);
    screen.keys("b");
    assert!(!screen.orders().iter().any(|order| matches!(order, Order::Browse(_))));
}

#[test]
fn answers_are_typed_into_one_line() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.app.select(1);
    screen.keys("n");
    assert!(screen.text().contains("photos.zip"));
    screen.keys("-2026");
    screen.press(KeyCode::Enter);
    let renamed = Command::Relocate { id: 1, filename: Some("photos-2026.zip".into()), directory: None };
    assert_eq!(screen.commands(), [renamed]);
    screen.app.answer(Answer::Told("Renamed to photos-2026 (1).zip".into()), screen.now);
    assert!(screen.text().contains("Renamed to photos-2026 (1).zip"));

    screen.keys("M");
    screen.send(Event::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)));
    screen.keys("elsewhere");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("The folder has to start with / or ~."));
    let start = if cfg!(windows) { "C:\\" } else { "/" };
    screen.press(KeyCode::Home);
    screen.keys(start);
    screen.press(KeyCode::Enter);
    let directory = Some(format!("{start}elsewhere").into());
    let moved = Command::Relocate { id: 1, filename: None, directory };
    assert_eq!(screen.commands(), [moved]);

    screen.app.select(7);
    screen.keys("@");
    screen.keys("later");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("'later' is not a time."), "{}", screen.text());
    (0..5).for_each(|_| screen.press(KeyCode::Backspace));
    screen.keys("+3h");
    screen.press(KeyCode::Enter);
    assert!(matches!(screen.commands()[..], [Command::StartAt(7, Some(_))]));

    screen.app.select(3);
    screen.keys("L");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Type or paste the new link."));
    screen.send(Event::Paste(" https://e.com/new ".into()));
    screen.press(KeyCode::Enter);
    assert_eq!(screen.commands(), [Command::Renew(3, "https://e.com/new".into())]);
}

#[test]
fn the_menu_holds_what_is_possible_and_nothing_else() {
    let mut screen = Screen::with(UNICODE, 80, 44, varied());
    screen.app.select(7);
    screen.keys("m");
    assert_screen("menu", &mut screen);
    screen.click("To the end");
    assert_eq!(screen.commands(), [Command::Queue(7, QueueMove::Last)]);
    screen.keys("mn");
    assert!(screen.text().contains("Rename"), "the keys work in the menu as well");
    screen.press(KeyCode::Esc);

    screen.app.select(1);
    screen.keys("m");
    let text = screen.text();
    assert!(text.contains("Unpack") && !text.contains("Move up") && !text.contains("Limit"), "{text}");
    screen.keys("w");
    assert!(screen.text().contains("[x] Nothing"), "{}", screen.text());
    screen.press(KeyCode::End);
    screen.press(KeyCode::Enter);
    assert_eq!(screen.commands(), [Command::WhenDone(WhenDone::ShutDown)]);

    // Space means the download, not one of its files.
    let mut screen = seeding(80, 44);
    screen.press(KeyCode::Enter);
    screen.press(KeyCode::Right);
    screen.keys("m ");
    assert_eq!(screen.commands(), [Command::Pause(5)]);

    // Also where not everything fits.
    let mut screen = Screen::with(UNICODE, 40, 8, varied());
    screen.keys("m");
    screen.press(KeyCode::End);
    assert!(screen.text().contains("Settings"), "{}", screen.text());
    screen.press(KeyCode::Enter);
    assert_eq!(screen.app.view, View::Settings);
}

#[test]
fn a_pattern_is_shown_before_it_is_added() {
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste("https://e.com/[001-120].jpg".into()));
    assert_screen("add-pattern", &mut screen);
    screen.click("120 of 120");
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Char(' '));
    assert_screen("choose-links", &mut screen);
    screen.press(KeyCode::Enter);
    screen.press(KeyCode::Enter);
    let mut added = 0;
    while let Some(request) = requests(&mut screen).pop() {
        assert_ne!(request.url, "https://e.com/002.jpg");
        added += 1;
        screen.app.answer(Answer::Added(Ok(Box::new(download(added, "x", Queued, |_| {})))), screen.now);
    }
    assert_eq!(added, 119);
    assert!(screen.text().contains("Added 119 downloads"));
}

fn looks(screen: &mut Screen) -> Vec<String> {
    let look = |order| if let Order::LookAtVideo(url) = order { Some(url) } else { None };
    screen.orders().into_iter().filter_map(look).collect()
}

const FILM: &str = "https://v.example/watch?v=1";

#[test]
fn a_video_is_recognised_and_offers_its_qualities() {
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste(FILM.into()));
    assert_eq!(looks(&mut screen), [FILM]);
    assert!(screen.text().contains("Looking at the page…"));
    screen.app.answer(Answer::Video(FILM.into(), Ok(Box::new(film()))), screen.now);
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Right);
    screen.press(KeyCode::Right);
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Char(' '));
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Enter);
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Char(' '));
    screen.press(KeyCode::Enter);
    assert_screen("add-video", &mut screen);
    screen.press(KeyCode::Tab);
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    let media = request.media.unwrap();
    assert_eq!((media.format, media.max_height), (MediaFormat::Compatible, Some(1080)));
    assert_eq!(media.subtitles, ["bn"]);
    assert_eq!(request.url, "https://v.example/watch", "as the site calls it");
    assert_eq!(request.folder, None);
}

#[test]
fn videos_of_a_playlist_go_into_a_folder() {
    const LIST: &str = "https://v.example/list";
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste(LIST.into()));
    // Impatient, but a list is shown first.
    screen.press(KeyCode::Enter);
    assert!(screen.flowing().contains("as soon as the"), "{}", screen.text());
    screen.app.answer(Answer::Video(LIST.into(), Ok(Box::new(playlist()))), screen.now);
    assert!(requests(&mut screen).is_empty());
    assert_screen("add-playlist", &mut screen);
    screen.click("24 of 24");
    screen.keys("* ");
    screen.press(KeyCode::Enter);
    screen.click("[ Add ]");
    let request = requests(&mut screen).remove(0);
    assert_eq!(request.folder.as_deref(), Some("Compilers, autumn 2026"));
    assert_eq!(
        (request.url.as_str(), request.filename.as_deref()),
        ("https://v.example/1", Some("Lecture 1"))
    );
    let one = download(1, "Lecture 1", Queued, |_| {});
    screen.app.answer(Answer::Added(Ok(Box::new(one))), screen.now);
    assert!(requests(&mut screen).is_empty() && screen.app.dialog.is_none());
}

#[test]
fn the_folder_of_a_playlist_leaves_with_it() {
    const LIST: &str = "https://v.example/list";
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste(LIST.into()));
    screen.app.answer(Answer::Video(LIST.into(), Ok(Box::new(playlist()))), screen.now);
    screen.send(Event::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)));
    screen.keys("https://e.com/a.iso");
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!((request.url.as_str(), request.folder), ("https://e.com/a.iso", None));
}

#[test]
fn a_page_may_hold_a_video() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.send(Event::Paste("https://e.com/news.html".into()));
    screen.click("[ Look for a video ]");
    assert_eq!(looks(&mut screen), ["https://e.com/news.html"]);
    let nothing = Refusal { code: error_code::NO_MEDIA, message: "There is no video on this page".into() };
    screen.app.answer(Answer::Video("https://e.com/news.html".into(), Err(nothing)), screen.now);
    let text = screen.text();
    assert!(
        text.contains("There is no video on this page") && text.contains("Enter Add as a file"),
        "{text}"
    );
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!((request.url.as_str(), request.media), ("https://e.com/news.html", None));
    screen.press(KeyCode::Esc);

    // For a page that was downloaded by mistake.
    screen.app.select(4);
    screen.keys("v");
    screen.read_links();
    assert_eq!(looks(&mut screen), ["https://example.com/files/4"]);
}

#[test]
fn another_link_forgets_the_video() {
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste(FILM.into()));
    looks(&mut screen);
    screen.press(KeyCode::Backspace);
    screen.keys("2");
    let other = "https://v.example/watch?v=2";
    assert_eq!(looks(&mut screen).last().map(String::as_str), Some(other));
    screen.app.answer(Answer::Video(FILM.into(), Ok(Box::new(film()))), screen.now);
    assert!(!screen.text().contains("Big Buck Bunny"), "it is about another page");
    screen.app.answer(Answer::Video(other.into(), Ok(Box::new(film()))), screen.now);
    assert!(screen.text().contains("Big Buck Bunny"));
    screen.send(Event::Key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)));
    assert!(!screen.text().contains("Big Buck Bunny"));
}

fn tools(origin: ToolOrigin, progress: Option<f64>) -> MediaTools {
    let tool = |name: &str, purpose: &str| MediaTool {
        name: name.into(),
        purpose: purpose.into(),
        is_required: true,
        origin,
        version: (origin != ToolOrigin::Missing).then(|| "8.1".into()),
        ..MediaTool::default()
    };
    let is_ready = origin != ToolOrigin::Missing;
    MediaTools {
        is_supported: true,
        is_ready,
        tools: vec![tool("yt-dlp", "Finds and fetches videos"), tool("FFmpeg", "Joins picture and sound")],
        download_size: if is_ready { 0 } else { 72 * MB },
        progress,
        error: None,
    }
}

#[test]
fn programs_for_videos_are_offered_and_watched() {
    let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
    screen.send(Event::Paste(FILM.into()));
    assert!(screen.orders().contains(&Order::Tools(ToolsAsk::Show)));
    let missing = Refusal { code: error_code::NEEDS_TOOLS, message: "The programs are missing".into() };
    screen.app.answer(Answer::Video(FILM.into(), Err(missing)), screen.now);
    screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::Missing, None))), screen.now);
    assert_screen("add-video-programs", &mut screen);
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("Without these programs, there is no video."));
    assert_eq!(screen.orders(), [], "never without being asked");
    screen.press(KeyCode::Enter);
    assert_eq!(screen.orders(), [Order::Tools(ToolsAsk::Get)]);
    screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::Missing, Some(0.43)))), screen.now);
    assert!(screen.text().contains("Getting the programs, 43%"), "{}", screen.text());
    screen.tick();
    assert_eq!(screen.orders(), [Order::Tools(ToolsAsk::Show)]);
    screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::Own, None))), screen.now);
    assert_eq!(looks(&mut screen), [FILM], "it looks again by itself");
}

#[test]
fn links_of_every_kind_can_be_pasted() {
    for link in ["ftp://e.com/a.zip", "FTPS://e.com/a.zip", "magnet:?xt=urn:btih:c12f"] {
        let mut screen = Screen::with(UNICODE, 80, 24, Vec::new());
        screen.send(Event::Paste(format!("Have a look: {link}")));
        assert!(screen.text().contains(&format!("Links         {link}")), "{}", screen.text());
    }
}

#[test]
fn what_is_known_is_asked_about() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.send(Event::Paste("https://e.com/1 https://e.com/2".into()));
    screen.press(KeyCode::Enter);
    let request = requests(&mut screen).remove(0);
    assert_eq!(request.if_known, IfKnown::Refuse);
    let known = Refusal { code: error_code::KNOWN, message: "It is in the list already".into() };
    screen.app.answer(Answer::Added(Err(known)), screen.now);
    requests(&mut screen);
    screen.app.answer(Answer::Added(Ok(Box::new(download(9, "2", Queued, |_| {})))), screen.now);
    let text = screen.text();
    assert!(
        text.contains("Already in the list") && text.contains("https://e.com/1 is in the list"),
        "{text}"
    );
    screen.keys("y");
    let again = requests(&mut screen).remove(0);
    assert_eq!((again.url.as_str(), again.if_known), ("https://e.com/1", IfKnown::Add));
}

#[test]
fn links_on_a_page_are_chosen_from_a_list() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.keys("p");
    screen.keys("https://e.com/course");
    screen.press(KeyCode::Enter);
    assert!(screen.orders().contains(&Order::LookAtPage("https://e.com/course".into())));
    assert!(screen.text().contains("Looking at https://e.com/course"));
    let link = |name: &str, kind, category: Option<&str>| FoundLink {
        url: format!("https://e.com/{name}"),
        kind,
        filename: (kind == LinkKind::File).then(|| name.to_owned()),
        category: category.map(str::to_owned),
        label: format!("About {name}"),
    };
    let links = vec![
        link("slides.pdf", LinkKind::File, Some("document")),
        link("talk.mp4", LinkKind::File, Some("video")),
        link("watch", LinkKind::Media, None),
        link("home", LinkKind::Page, None),
        link("notes.pdf", LinkKind::File, Some("document")),
    ];
    let page = PageLinks { title: "Course material".into(), links };
    screen.app.answer(Answer::Page("https://e.com/course".into(), Ok(page)), screen.now);
    assert_screen("page-links", &mut screen);
    screen.keys("t");
    assert!(screen.text().contains("Documents, 2") && !screen.text().contains("About talk.mp4"));
    screen.keys("*");
    screen.keys("tttt");
    screen.keys("/watch");
    assert!(screen.text().contains("All types, 1"), "{}", screen.text());
    screen.press(KeyCode::Enter);
    screen.press(KeyCode::Enter);
    let first = requests(&mut screen).remove(0);
    assert_eq!(
        (first.url.as_str(), first.folder.as_deref()),
        ("https://e.com/talk.mp4", Some("Course material"))
    );
    assert_eq!(first.referrer.as_deref(), Some("https://e.com/course"));
    screen.app.answer(Answer::Added(Err("No".into())), screen.now);
    let second = requests(&mut screen).remove(0);
    assert!(second.url.ends_with("watch") && second.media.is_some());
    screen.app.answer(Answer::Added(Ok(Box::new(download(9, "watch", Queued, |_| {})))), screen.now);
    assert!(screen.text().contains("1 of 2 could not be added. No"), "{}", screen.text());
}

#[test]
fn settings_are_changed_in_place() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.keys(",");
    screen.app.tick(screen.now);
    assert!(screen.orders().contains(&Order::Tools(ToolsAsk::Show)));
    screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::System, None))), screen.now);
    assert_screen("settings", &mut screen);
    screen.press(KeyCode::Down);
    screen.press(KeyCode::Char(' '));
    let commands = screen.commands();
    assert!(matches!(&commands[..], [Command::Update(patch)] if patch.sort_into_folders == Some(true)));
    screen.click("Simultaneous downloads");
    assert!(screen.text().contains("1 to 20 downloads at the same time"));
    screen.press(KeyCode::Backspace);
    screen.keys("x");
    screen.press(KeyCode::Enter);
    assert!(screen.text().contains("'x' is not a whole number"), "{}", screen.text());
    screen.press(KeyCode::Backspace);
    screen.keys("5");
    screen.press(KeyCode::Enter);
    let commands = screen.commands();
    assert!(matches!(&commands[..], [Command::Update(patch)] if patch.max_concurrent == Some(5)));

    screen.click("Speed limit");
    screen.press(KeyCode::Enter);
    let commands = screen.commands();
    assert!(
        matches!(&commands[..], [Command::Update(patch)] if patch.speed_limit == Some(0)),
        "{commands:?}"
    );

    screen.press(KeyCode::End);
    assert!(screen.text().contains("Lists of trackers"));
    screen.press(KeyCode::Esc);
    assert_eq!(screen.app.view, View::Downloads);
    let mut screen = Screen::with(UNICODE, 40, 8, varied());
    screen.keys(",");
    screen.press(KeyCode::PageDown);
    assert!(screen.lines()[0].contains("Settings"), "{}", screen.text());
}

#[test]
fn programs_can_be_updated_and_deleted_in_the_settings() {
    let mut screen = Screen::with(UNICODE, 80, 24, varied());
    screen.keys(",");
    screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::Own, None))), screen.now);
    while !screen.text().contains("Programs for videos") {
        screen.press(KeyCode::PageDown);
    }
    screen.click("Programs for videos");
    assert_screen("programs", &mut screen);
    screen.keys("d");
    screen.keys("y");
    assert!(screen.orders().contains(&Order::Tools(ToolsAsk::Remove)));
}

#[test]
fn whatever_the_size_nothing_breaks_with_the_new_views() {
    for width in [40, 41, 57, 62, 80, 113, 200] {
        for height in [8, 9, 13, 16, 24, 50] {
            let mut screen = Screen::with(ASCII, width, height, varied());
            planned(
                &mut screen,
                EngineStatus {
                    waits_until: Some(NOW + 3600),
                    is_slow: true,
                    when_done: WhenDone::Sleep,
                    when_done_at: Some(NOW + 9),
                },
            );
            for keys in ["m", ",", "p", "n", "@"] {
                screen.keys(keys);
                assert!(screen.text().is_ascii(), "{}", screen.text());
                screen.press(KeyCode::Down);
                screen.press(KeyCode::Esc);
                screen.press(KeyCode::Esc);
            }
            screen.send(Event::Paste(FILM.into()));
            screen.app.answer(Answer::Tools(Ok(tools(ToolOrigin::Missing, None))), screen.now);
            screen.app.answer(Answer::Video(FILM.into(), Ok(Box::new(playlist()))), screen.now);
            for _ in 0..8 {
                screen.press(KeyCode::Tab);
                assert!(screen.text().is_ascii(), "{}", screen.text());
            }
        }
    }
}
