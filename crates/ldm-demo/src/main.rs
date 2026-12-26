//! An engine that only pretends, for screenshots and for trying views without waiting for servers and
//! peers. It speaks the local API on `LDM_SOCKET`; see `apps/linux/README.md`.
//!
//! Everything in it is made up and moves the same way every time.

mod extras;
mod listener;

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldm_ipc::Paths;
use ldm_ipc::protocol::{
    EngineInfo, InspectParams, PROTOCOL_VERSION, Remove, Request, SelectFilesParams, SetPriorityParams,
    SpeedLimit, error_code,
};
use ldm_ipc::types::format::{TextInput, display_text};
use ldm_ipc::types::{
    AddRequest, Category, Connection, DownloadDetails, DownloadInfo, DownloadState, IfKnown, Kind, MAP_CELLS,
    Peer, Priority, Settings, SettingsPatch, Source, SourceRole, SourceState, Stats, TorrentDetails,
    TorrentFile, TorrentPreview, Traffic,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use extras::Extras;
use listener::Client;

const TICKS_PER_SECOND: u64 = 4;
const KB: u64 = 1_000;
const MB: u64 = 1_000 * KB;
const GB: u64 = 1_000 * MB;
const TB: u64 = 1_000 * GB;

struct Item {
    info: DownloadInfo,
    details: DownloadDetails,
    /// Around which the speed varies.
    pace: u64,
    upload_pace: u64,
}

struct World {
    items: BTreeMap<u64, Item>,
    settings: Settings,
    listeners: Vec<Sender<String>>,
    history: Vec<u64>,
    upload_history: Vec<u64>,
    hours: Vec<Traffic>,
    random: Random,
    ticks: u64,
    extras: Extras,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 10_000) as f64 / 10_000.0
    }

    fn around(&mut self, value: u64) -> u64 {
        (value as f64 * (0.75 + 0.5 * self.next())) as u64
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn main() -> Result<(), Box<dyn Error>> {
    let scene = std::env::args().nth(1).unwrap_or_else(|| "everyday".into());
    let paths = Paths::from_env();
    if std::env::var_os("LDM_SOCKET").is_none() && std::env::var_os("LDM_STATE_DIR").is_none() {
        return Err(
            "set LDM_STATE_DIR to an empty folder, so that this does not replace the real engine".into()
        );
    }
    std::fs::create_dir_all(&paths.state_dir)?;
    let world = Arc::new(Mutex::new(World::new(&scene)?));
    println!("Showing “{scene}” on {}", paths.socket.display());

    let ticking = world.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(1000 / TICKS_PER_SECOND));
            ticking.lock().unwrap().tick();
        }
    });
    listener::accept(&paths.socket, |client| {
        let world = world.clone();
        thread::spawn(move || serve(client, &world));
    })?;
    Ok(())
}

fn serve(client: Box<dyn Client>, world: &Mutex<World>) {
    let mut client = BufReader::new(client);
    let mut line = String::new();
    loop {
        line.clear();
        let Ok(1..) = client.read_line(&mut line) else {
            return;
        };
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            return;
        };
        // In one piece, because every write to a pipe wakes the other end.
        let mut say = |message: Value| client.get_mut().write_all(format!("{message}\n").as_bytes()).is_ok();
        let id = request.id.clone().unwrap_or_default();
        if request.method == "events.subscribe" {
            let (sender, events) = channel();
            let snapshot = {
                let mut world = world.lock().unwrap();
                world.listeners.push(sender);
                let downloads: Vec<_> = world.items.values().map(|item| &item.info).collect();
                json!({"downloads": downloads, "settings": world.settings, "status": world.extras.status})
            };
            say(json!({"jsonrpc": "2.0", "id": id, "result": {}}));
            say(json!({"jsonrpc": "2.0", "method": "snapshot", "params": snapshot}));
            for event in events {
                if !say(serde_json::from_str(&event).unwrap()) {
                    return;
                }
            }
            return;
        }
        if matches!(request.method.as_str(), "torrent.inspect" | "media.inspect" | "page.links") {
            // Others take their time.
            thread::sleep(Duration::from_millis(1200));
        }
        let answer = world.lock().unwrap().answer(&request.method, request.params);
        let message = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((error_code::KNOWN, message)) => {
                let data = json!({"id": world.lock().unwrap().extras.known});
                let error = json!({"code": error_code::KNOWN, "message": message, "data": data});
                json!({"jsonrpc": "2.0", "id": id, "error": error})
            }
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        };
        if !say(message) {
            return;
        }
        if request.method == "engine.shutdown" {
            std::process::exit(0);
        }
    }
}

type Answer = Result<Value, (i64, String)>;

fn read<T: DeserializeOwned>(params: Value) -> Result<T, (i64, String)> {
    serde_json::from_value(params).map_err(|error| (error_code::INVALID_PARAMS, error.to_string()))
}

impl World {
    fn new(scene: &str) -> Result<Self, String> {
        let mut world = Self {
            items: BTreeMap::new(),
            settings: Settings { download_dir: folder(), ..Settings::default() },
            listeners: Vec::new(),
            history: Vec::new(),
            upload_history: Vec::new(),
            hours: Vec::new(),
            random: Random(0x2545_f491_4f6c_dd1d),
            ticks: 0,
            extras: Extras::new(scene != "empty"),
        };
        match scene {
            "everyday" => everyday(&mut world),
            "extreme" => extreme(&mut world),
            "many" => many(&mut world),
            "failed" => failed(&mut world),
            "empty" => return Ok(world),
            other => {
                return Err(format!("no scene “{other}”; choose everyday, extreme, many, failed or empty"));
            }
        }
        world.make_past();
        Ok(world)
    }

    fn make_past(&mut self) {
        let start = now() / 3600 * 3600 - 30 * 24 * 3600;
        for hour in 0..=30 * 24 {
            let of_day = (start / 3600 + hour) % 24;
            let is_quiet_day = (hour / 24) % 7 == 2 || (hour / 24) % 9 == 4;
            if of_day < 7 || is_quiet_day || self.random.next() < 0.6 {
                continue;
            }
            let downloaded = (self.random.next().powi(3) * 3.2 * GB as f64) as u64;
            self.hours.push(Traffic {
                hour: start + hour * 3600,
                downloaded,
                uploaded: downloaded / 9,
                files: 1 + (self.random.next() * 4.0) as u32,
            });
        }
        for second in 0..300 {
            let (mut speed, mut sent) = (0, 0);
            for item in self.items.values() {
                let get = |samples: &[u64]| {
                    (samples.len() + second).checked_sub(300).and_then(|index| samples.get(index)).copied()
                };
                if item.info.state.is_active() || item.info.state == DownloadState::Seeding {
                    speed += get(&item.details.speed_history).unwrap_or(0);
                    sent += get(&item.details.upload_history).unwrap_or(0);
                }
            }
            self.history.push(speed);
            self.upload_history.push(sent);
        }
    }

    fn add(&mut self, name: &str, state: DownloadState, total: Option<u64>, downloaded: u64) -> &mut Item {
        let id = self.items.keys().last().map_or(1, |id| id + 1);
        let created_at = now() - 4000 + id * 60;
        let mut info = DownloadInfo {
            id,
            url: format!("https://downloads.example.org/files/{}", name.replace(' ', "%20")),
            filename: name.into(),
            directory: folder(),
            state,
            total,
            downloaded,
            speed: 0,
            eta_seconds: None,
            connections: 0,
            resumable: Some(true),
            speed_limit: 0,
            error: None,
            created_at,
            finished_at: state.is_finished().then_some(created_at + 700),
            kind: Kind::Http,
            priority: Priority::Normal,
            sources: 0,
            uploaded: 0,
            upload_speed: 0,
            verified: false,
            category: category_of(name),
            start_at: None,
            page: None,
            needs_new_link: false,
            awaits_link: false,
            is_page: false,
            unpacked: None,
            text: Default::default(),
        };
        describe(&mut info);
        let host = |host: &str, role| Source { host: host.into(), role, downloaded, ..Source::default() };
        let details = DownloadDetails {
            id,
            sources: vec![host("downloads.example.org", SourceRole::Origin)],
            average_speed: 8 * MB,
            peak_speed: 12 * MB,
            active_seconds: 1 + downloaded / (8 * MB),
            ..DownloadDetails::default()
        };
        self.items.insert(id, Item { info, details, pace: 0, upload_pace: 0 });
        self.items.get_mut(&id).unwrap()
    }

    fn tick(&mut self) {
        self.ticks += 1;
        let is_second = self.ticks.is_multiple_of(TICKS_PER_SECOND);
        let (mut speed, mut sent) = (0, 0);
        let mut events = Vec::new();
        for item in self.items.values_mut() {
            if !matches!(item.info.state, DownloadState::Downloading | DownloadState::Seeding) {
                continue;
            }
            item.advance(&mut self.random, is_second);
            speed += item.info.speed;
            sent += item.info.upload_speed;
            events.push(json!({"type": "updated", "data": item.info}));
        }
        if is_second {
            for (history, value) in [(&mut self.history, speed), (&mut self.upload_history, sent)] {
                history.push(value);
                let excess = history.len().saturating_sub(300);
                history.drain(..excess);
            }
        }
        for event in events {
            self.tell(event);
        }
    }

    fn tell(&mut self, event: Value) {
        let message = json!({"jsonrpc": "2.0", "method": "event", "params": event}).to_string();
        self.listeners.retain(|listener| listener.send(message.clone()).is_ok());
    }

    fn change(&mut self, id: u64, change: impl FnOnce(&mut Item)) -> Answer {
        let item =
            self.items.get_mut(&id).ok_or((error_code::NOT_FOUND, "there is no such download".into()))?;
        change(item);
        describe(&mut item.info);
        let info = json!(item.info);
        self.tell(json!({"type": "updated", "data": info}));
        Ok(info)
    }

    fn answer(&mut self, method: &str, params: Value) -> Answer {
        let id = params["id"].as_u64().unwrap_or(0);
        let pause = |item: &mut Item| {
            let is_complete = item.info.state == DownloadState::Seeding;
            item.info.state = if is_complete { DownloadState::Completed } else { DownloadState::Paused };
            item.rest();
        };
        let resume = |item: &mut Item| {
            item.info.state = DownloadState::Downloading;
            item.info.error = None;
            item.pace = item.pace.max(4 * MB);
        };
        match method {
            "engine.info" => {
                let info = EngineInfo {
                    version: "demo".into(),
                    protocol: PROTOCOL_VERSION,
                    pid: std::process::id(),
                };
                Ok(json!(info))
            }
            "engine.shutdown" => Ok(json!({})),
            "download.list" => Ok(json!(self.items.values().map(|item| &item.info).collect::<Vec<_>>())),
            "download.add" => {
                let request: AddRequest = read(params)?;
                let twin = self.items.values().find(|item| item.info.url == request.url);
                if let Some(twin) = twin.filter(|_| request.if_known == IfKnown::Refuse) {
                    let message = format!("“{}” is in the list already", twin.info.filename);
                    self.extras.known = Some(twin.info.id);
                    return Err((error_code::KNOWN, message));
                }
                let name = request.filename.clone().unwrap_or_else(|| "new download.iso".into());
                let is_torrent = request.torrent.is_some() || request.url.starts_with("magnet:");
                let item = self.add(&name, DownloadState::Downloading, Some(700 * MB), 0);
                item.pace = 5 * MB;
                item.info.url = request.url;
                item.info.priority = request.priority;
                item.info.speed_limit = request.speed_limit;
                item.details.checksum = request.checksum;
                if is_torrent {
                    let mut files = preview().files;
                    for file in &mut files {
                        file.selected =
                            request.files.as_ref().is_none_or(|files| files.contains(&file.index));
                    }
                    item.make_torrent(files, 3);
                }
                if let Some(media) = request.media {
                    let lines = media.max_height.unwrap_or(2160);
                    let has_picture = media.format.has_picture();
                    item.info.filename = "Big Buck Bunny.mp4".into();
                    item.make_video(&if has_picture { format!("{lines}p60") } else { "Sound".into() });
                }
                if let Some(folder) = request.folder {
                    item.info.directory.push(folder);
                }
                if request.start_at.is_some() {
                    item.info.start_at = request.start_at;
                    item.info.state = DownloadState::Queued;
                }
                if request.start_paused {
                    item.info.state = DownloadState::Paused;
                }
                describe(&mut item.info);
                let info = json!(item.info);
                self.tell(json!({"type": "added", "data": info}));
                Ok(info)
            }
            "download.pause" => self.change(id, pause),
            "download.resume" => self.change(id, resume),
            "download.cancel" => self.change(id, |item| {
                item.info.state = DownloadState::Cancelled;
                item.info.downloaded = 0;
                item.rest();
            }),
            "download.remove" => {
                let Remove { id, .. } = read(params)?;
                self.items.remove(&id);
                self.tell(json!({"type": "removed", "data": id}));
                Ok(json!({}))
            }
            "download.set_speed_limit" => {
                let SpeedLimit { id, speed_limit } = read(params)?;
                self.change(id, |item| item.info.speed_limit = speed_limit)
            }
            "download.set_priority" => {
                let SetPriorityParams { id, priority } = read(params)?;
                self.change(id, |item| item.info.priority = priority)
            }
            "download.select_files" => {
                let SelectFilesParams { id, files } = read(params)?;
                self.change(id, |item| {
                    if let Some(torrent) = &mut item.details.torrent {
                        for file in &mut torrent.files {
                            file.selected = files.contains(&file.index);
                        }
                    }
                })
            }
            "download.get" => match self.items.get(&id) {
                Some(item) => Ok(json!(item.info)),
                None => Err((error_code::NOT_FOUND, "there is no such download".into())),
            },
            "download.details" => match self.items.get(&id) {
                Some(item) => Ok(json!(item.details)),
                None => Err((error_code::NOT_FOUND, "there is no such download".into())),
            },
            "torrent.inspect" => {
                let InspectParams { url, .. } = read(params)?;
                match url.is_some_and(|url| url.contains("nobody")) {
                    true => Err((error_code::INVALID, "nobody who has this torrent answers".into())),
                    false => Ok(json!(preview())),
                }
            }
            "download.pause_all" | "download.resume_all" => {
                let pauses = method == "download.pause_all";
                let ids: Vec<u64> = self
                    .items
                    .values()
                    .filter(|item| match pauses {
                        true => item.info.state.can_pause(),
                        false => item.info.state == DownloadState::Paused,
                    })
                    .map(|item| item.info.id)
                    .collect();
                for id in ids {
                    if pauses {
                        self.change(id, pause)?
                    } else {
                        self.change(id, resume)?
                    };
                }
                Ok(json!({}))
            }
            "stats.get" => Ok(json!(Stats {
                speed: self.history.last().copied().unwrap_or(0),
                upload_speed: self.upload_history.last().copied().unwrap_or(0),
                speed_history: self.history.clone(),
                upload_history: self.upload_history.clone(),
                hours: self.hours.clone(),
                total_downloaded: 1_834 * GB + self.ticks * MB,
                total_uploaded: 212 * GB,
                total_files: if self.items.is_empty() { 0 } else { 1_482 },
                free_space: Some(61 * GB),
            })),
            "settings.get" => Ok(json!(self.settings)),
            "settings.update" => {
                let patch: SettingsPatch = read(params)?;
                let mut settings = json!(self.settings);
                for (key, value) in json!(patch).as_object().into_iter().flatten() {
                    settings[key] = value.clone();
                }
                self.settings = read(settings.clone())?;
                self.tell(json!({"type": "settings", "data": settings}));
                self.extras.status.is_slow = self.settings.slow_now || self.settings.slow_hours.is_on;
                self.extras.status.waits_until = self.settings.download_hours.is_on.then(|| now() + 5400);
                self.tell_status();
                Ok(settings)
            }
            _ => self.answer_extras(method, params),
        }
    }
}

fn category_of(name: &str) -> Option<String> {
    Category::defaults().into_iter().find(|category| category.holds(name)).map(|category| category.id)
}

fn describe(info: &mut DownloadInfo) {
    let note = match (info.state, info.start_at) {
        (DownloadState::Queued, Some(_)) => Some("Starts at 02:00"),
        (DownloadState::Processing, _) if info.kind == Kind::Media => Some("Joining picture and sound"),
        (DownloadState::Processing, _) => Some("Unpacking"),
        _ => None,
    };
    info.text = display_text(&TextInput {
        state: info.state,
        total: info.total,
        downloaded: info.downloaded,
        speed: info.speed,
        eta_seconds: info.eta_seconds,
        error: info.error.as_deref(),
        uploaded: info.uploaded,
        upload_speed: info.upload_speed,
        note,
    });
}

fn folder() -> std::path::PathBuf {
    std::env::home_dir().unwrap_or_default().join("Downloads")
}

fn preview() -> TorrentPreview {
    let file = |index, path: &str, size| TorrentFile {
        index,
        path: path.into(),
        size,
        selected: true,
        downloaded: 0,
    };
    let files = vec![
        file(0, "Big Buck Bunny.mkv", 691 * MB),
        file(1, "Extras/Making of.mkv", 214 * MB),
        file(2, "Extras/Stills/poster.png", 4 * MB),
        file(3, "Extras/Stills/forest.png", 6 * MB),
        file(4, "Subtitles/bn.srt", 92 * KB),
        file(5, "Subtitles/en.srt", 88 * KB),
        file(6, "readme.txt", 2 * KB),
    ];
    TorrentPreview {
        name: "Big Buck Bunny".into(),
        info_hash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".into(),
        total: files.iter().map(|file| file.size).sum(),
        files,
    }
}

impl Item {
    fn rest(&mut self) {
        let info = &mut self.info;
        (info.speed, info.upload_speed, info.connections, info.sources) = (0, 0, 0, 0);
        info.eta_seconds = None;
        self.details.connections.clear();
        for source in &mut self.details.sources {
            (source.speed, source.connections) = (0, 0);
            if source.state == SourceState::Active {
                source.state = SourceState::Idle;
            }
        }
    }

    /// Splits the file among `count` connections, each of which has done its share of the progress.
    fn run(&mut self, count: u64, pace: u64, random: &mut Random) {
        self.pace = pace;
        self.info.connections = count as u32;
        let total = self.info.total.unwrap_or(0);
        let part = total / count.max(1);
        let fraction = self.info.fraction().unwrap_or(0.0);
        self.details.connections = (0..count)
            .map(|index| {
                let start = index * part;
                let done = (part as f64 * (fraction * (0.5 + random.next())).min(0.97)) as u64;
                let end = if index + 1 == count { total } else { start + part };
                Connection { source: 0, start, position: start + done, end, speed: pace / count }
            })
            .collect();
        self.make_map();
        let length = 40 + (random.next() * 260.0) as usize;
        self.details.speed_history = (0..length)
            .map(|second| {
                let wave = 1.0 + 0.25 * (second as f64 / 17.0).sin();
                let dip = if (90..96).contains(&second) { 0.15 } else { 1.0 };
                (random.around(pace) as f64 * wave * dip) as u64
            })
            .collect();
        self.details.peak_speed = self.details.speed_history.iter().copied().max().unwrap_or(0);
        self.details.average_speed = pace;
    }

    fn make_map(&mut self) {
        let Some(total) = self.info.total.filter(|&total| total > 0) else { return };
        if self.info.kind == Kind::Media {
            return;
        }
        if self.info.kind == Kind::Torrent {
            // Its pieces come in any order.
            let there = self.info.fraction().unwrap_or(0.0) * 100.0;
            let order = |cell: u64| (cell * 73 + cell * cell * 5) % 101;
            let percent = |cell| (there * 1.15 - order(cell) as f64).clamp(-1.0, 7.0) * 15.0;
            self.details.map =
                (0..MAP_CELLS as u64).map(|cell| percent(cell).clamp(0.0, 100.0) as u8).collect();
            return;
        }
        let cells = MAP_CELLS as u64;
        let done = |start: u64, end: u64| {
            let overlaps =
                self.details.connections.iter().map(|connection| {
                    connection.position.min(end).saturating_sub(connection.start.max(start))
                });
            overlaps.sum::<u64>()
        };
        let edge = |cell: u64| (u128::from(total) * u128::from(cell) / u128::from(cells)) as u64;
        self.details.map = (0..cells)
            .map(|cell| {
                let (start, end) = (edge(cell), edge(cell + 1));
                (done(start, end) * 100 / (end - start).max(1)).min(100) as u8
            })
            .collect();
    }

    fn make_torrent(&mut self, files: Vec<TorrentFile>, peers: usize) {
        self.info.kind = Kind::Torrent;
        if !self.info.url.starts_with("magnet:") {
            self.info.url =
                "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny".into();
        }
        const CLIENTS: [&str; 5] =
            ["qBittorrent 5.1", "Transmission 4.0", "Deluge 2.2", "libtorrent 2.0", ""];
        self.details.sources.clear();
        self.details.torrent = Some(TorrentDetails {
            info_hash: "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".into(),
            files,
            peers: (0..peers)
                .map(|index| Peer {
                    address: format!("198.51.100.{}:{}", 11 + index * 7, 51_413 + index),
                    client: CLIENTS[index % CLIENTS.len()].into(),
                    speed: if index % 4 == 3 { 0 } else { self.pace / (index as u64 + 2) },
                    upload_speed: if index % 3 == 1 { 240 * KB / (index as u64 + 1) } else { 0 },
                    progress: 1.0 - index as f64 * 0.07 % 1.0,
                })
                .collect(),
            known_peers: peers as u32 * 6 + 5,
            trackers: vec![
                "udp://tracker.example.org:1337".into(),
                "https://tracker.example.net/announce".into(),
            ],
            piece_length: 1 << 20,
            pieces: 900,
            is_private: false,
        });
    }

    fn advance(&mut self, random: &mut Random, is_second: bool) {
        let info = &mut self.info;
        let limit = if info.speed_limit > 0 { info.speed_limit } else { u64::MAX };
        let previous = if info.speed == 0 { self.pace } else { info.speed };
        info.speed = ((previous * 3 + random.around(self.pace)) / 4).min(limit);
        if self.upload_pace > 0 {
            info.upload_speed = random.around(self.upload_pace);
            info.uploaded += info.upload_speed / TICKS_PER_SECOND;
        }
        if info.state == DownloadState::Seeding {
            info.speed = 0;
        }
        let step = info.speed / TICKS_PER_SECOND;
        // Starts again before it ends, so that a scene can be looked at for long.
        let last = info.total.unwrap_or(u64::MAX) / 100 * 97;
        let goes_on = info.downloaded < last && info.state == DownloadState::Downloading;
        if goes_on {
            info.downloaded += step;
        }
        info.eta_seconds =
            info.total.and_then(|total| (total - info.downloaded.min(total)).checked_div(info.speed));
        describe(info);
        let count = self.details.connections.len() as u64;
        for connection in &mut self.details.connections {
            connection.speed = random.around(info.speed / count.max(1));
            if goes_on {
                connection.position = (connection.position + step / count.max(1)).min(connection.end);
            }
        }
        if is_second {
            for (history, value) in [
                (&mut self.details.speed_history, info.speed),
                (&mut self.details.upload_history, info.upload_speed),
            ] {
                history.push(value);
                let excess = history.len().saturating_sub(300);
                history.drain(..excess);
            }
            self.details.peak_speed = self.details.peak_speed.max(info.speed);
            self.details.active_seconds += 1;
            let everything = self.details.sources.iter().map(|source| source.speed).sum::<u64>().max(1);
            for source in &mut self.details.sources {
                if source.state == SourceState::Active {
                    source.downloaded += info.speed * source.speed / everything;
                    source.speed = info.speed * source.speed / everything;
                }
            }
        }
        self.make_map();
    }
}

/// Host, role, state, connections, share of the file and note.
type SourceRow<'a> = (&'a str, SourceRole, SourceState, u32, f64, Option<&'a str>);

fn sources(item: &mut Item, sources: &[SourceRow<'_>]) {
    let (speed, downloaded) = (item.pace as f64, item.info.downloaded as f64);
    item.details.sources = sources
        .iter()
        .map(|&(host, role, state, connections, share, note)| Source {
            host: host.into(),
            role,
            state,
            connections,
            speed: if state == SourceState::Active { (speed * share) as u64 } else { 0 },
            downloaded: (downloaded * share) as u64,
            note: note.map(Into::into),
        })
        .collect();
    item.info.sources = sources.iter().filter(|source| source.2 == SourceState::Active).count() as u32;
}

fn everyday(world: &mut World) {
    use DownloadState::*;
    let mut random = Random(77);

    let item = world.add("budget 2026.xlsx", Completed, Some(48 * KB), 48 * KB);
    item.details.active_seconds = 1;
    let item = world.add("node-v24.12.0-linux-x64.tar.xz", Completed, Some(31 * MB), 31 * MB);
    item.info.verified = true;
    item.details.checksum =
        Some("sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into());
    world.add("lecture-07 recording.mp4", Cancelled, Some(1_200 * MB), 0);
    let item = world.add("Invoice archive.zip", DownloadState::Failed, Some(220 * MB), 41 * MB);
    item.info.error = Some("the server answered 403 Forbidden".into());
    item.info.page = Some("https://accounts.example.org/invoices".into());
    item.info.needs_new_link = true;
    describe(&mut item.info);

    let item = world.add("Cosmos Laundromat", Seeding, Some(1_100 * MB), 1_100 * MB);
    item.info.verified = true;
    item.info.uploaded = 430 * MB;
    item.upload_pace = 640 * KB;
    item.make_torrent(preview().files, 4);
    item.details.upload_history = (0..220).map(|_| random.around(640 * KB)).collect();
    item.details.speed_history = vec![0; 220];

    world.add("fedora-workstation-44.x86_64.iso", Paused, Some(2_300 * MB), 900 * MB);
    let item = world.add("icon set.zip", Completed, Some(18 * MB), 18 * MB);
    item.info.unpacked = Some(folder().join("icon set"));
    let item = world.add("results", Completed, Some(61 * KB), 61 * KB);
    item.info.is_page = true;
    let item = world.add("nightly image.img.xz", Queued, Some(1_900 * MB), 0);
    item.info.start_at = Some(now() + 6 * 3600);
    describe(&mut item.info);
    let item = world.add("Interview with the team.mkv", Processing, Some(260 * MB), 260 * MB);
    item.make_video("1080p · VP9 · Opus");
    describe(&mut item.info);
    let item = world.add("OpenStreetMap south-asia.osm.pbf", Queued, Some(4_800 * MB), 0);
    item.info.priority = Priority::Low;

    let item = world.add("Big Buck Bunny", Downloading, Some(915 * MB), 330 * MB);
    item.upload_pace = 380 * KB;
    item.info.uploaded = 42 * MB;
    item.run(12, 6 * MB, &mut random);
    item.info.connections = 9;
    let mut files = preview().files;
    for (index, file) in files.iter_mut().enumerate() {
        file.downloaded = file.size * [47, 21, 100, 80, 100, 100, 100][index] / 100;
        file.selected = index != 1;
    }
    item.make_torrent(files, 9);
    let length = item.details.speed_history.len();
    item.details.upload_history = (0..length).map(|_| random.around(380 * KB)).collect();
    item.details.connections.clear();

    let item = world.add("Bangla voice corpus.tar.zst", Downloading, None, 380 * MB);
    item.run(1, 3 * MB, &mut random);
    item.info.resumable = Some(false);
    item.details.connections.clear();
    sources(item, &[("data.example.edu", SourceRole::Origin, SourceState::Active, 1, 1.0, None)]);

    let item = world.add("Big Buck Bunny 60fps 4K.mp4", Downloading, Some(310 * MB), 96 * MB);
    item.run(4, 7 * MB, &mut random);
    item.make_video("1080p60 · H.264 · AAC");
    let item = world.add("blender-5.1.0-linux-x64.tar.xz", Downloading, Some(412 * MB), 171 * MB);
    item.info.priority = Priority::High;
    item.run(8, 11 * MB, &mut random);
    item.details.checksum =
        Some("sha256:2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae".into());
    use SourceRole::*;
    use SourceState::*;
    sources(
        item,
        &[
            ("download.blender.example", Origin, Active, 3, 0.31, None),
            ("mirror.example.edu", Mirror, Active, 4, 0.52, None),
            ("gh-proxy.example.com", Proxy, Slow, 0, 0.05, Some("Much slower than the others")),
            ("ftp.example.net", Mirror, Active, 1, 0.12, None),
            (
                "mirror.example.jp",
                Mirror,
                SourceState::Failed,
                0,
                0.0,
                Some("The file there is a different one"),
            ),
        ],
    );
}

fn extreme(world: &mut World) {
    use DownloadState::*;
    let mut random = Random(5);
    let long = "An extraordinarily long file name that somebody has given to this recording of the annual general \
                meeting including every single topic and the names of all participants – final version 2 (corrected)";
    world.add("empty.txt", Completed, Some(0), 0);
    world.add(&format!("{long}.mp4"), Completed, Some(3 * TB), 3 * TB);
    world.add("بيانات الأبحاث النهائية.tar.gz", Paused, Some(17 * GB), 2 * GB);
    let item = world.add(&"x".repeat(240), Failed, Some(1), 0);
    item.info.error = Some(
        "no secure connection to a-server-with-a-very-long-name.and-many.parts.example.com: the connection was \
         closed while the certificate was being checked, and this is all that is known"
            .into(),
    );
    describe(&mut item.info);
    let item = world.add("tiny.bin", Downloading, Some(3), 1);
    item.run(1, 1, &mut random);
    let item = world.add("stalled.bin", Downloading, Some(80 * GB), 20 * GB);
    item.run(2, 0, &mut random);
    item.details.speed_history = vec![0; 300];
    item.details.average_speed = 0;
    item.details.peak_speed = 0;

    let item = world.add("everything", Downloading, Some(900 * GB), 450 * GB);
    item.run(1, 900 * MB, &mut random);
    let files = (0..3000)
        .map(|index| TorrentFile {
            index,
            path: format!("Volume {}/Chapter {}/{index} {long}.flac", index / 500 + 1, index / 50 % 10 + 1),
            size: u64::from(index) * MB,
            downloaded: u64::from(index) * MB / 2,
            selected: index % 3 > 0,
        })
        .collect();
    item.make_torrent(files, 60);

    let item = world.add(&format!("{long} – backup.img"), Downloading, Some(5 * TB), 1_234 * GB);
    item.info.priority = Priority::High;
    item.info.verified = true;
    item.run(32, 2_400 * MB, &mut random);
    sources(
        item,
        &[
            (
                "a-server-with-a-very-long-name.and-many.parts.in-a-data-centre.somewhere.example.com",
                SourceRole::Origin,
                SourceState::Active,
                31,
                0.999,
                None,
            ),
            ("b.example", SourceRole::Mirror, SourceState::Active, 1, 0.001, None),
        ],
    );
}

fn many(world: &mut World) {
    use DownloadState::*;
    let mut random = Random(9);
    let kinds = ["iso", "zip", "mp4", "pdf", "tar.gz", "png", "flac", "epub", "deb", "txt"];
    for number in 1..=500u64 {
        let state = match number {
            498.. => Downloading,
            480..498 => Queued,
            _ => [Completed, Completed, Completed, Paused, Failed][(number % 5) as usize],
        };
        let size = (random.next() * 900.0) as u64 * MB + number;
        let downloaded = if state == Completed { size } else { size / 3 };
        let name = format!("download {number:03}.{}", kinds[(number % 10) as usize]);
        let downloaded = if state == Queued { 0 } else { downloaded };
        let item = world.add(&name, state, Some(size), downloaded);
        if state == Failed {
            item.info.error = Some("the server answered 503 Service Unavailable".into());
            describe(&mut item.info);
        }
        if state == Downloading {
            item.run(4, 3 * MB, &mut random);
        }
    }
}

fn failed(world: &mut World) {
    for (name, error) in [
        ("report.pdf", "the server answered 404 Not Found"),
        ("course videos.zip", "the server answered 403 Forbidden"),
        ("backup.img", "the disk is full"),
        ("photos.zip", "no permission to write to the download folder"),
        ("nightly.tar.gz", "the server now offers a different file"),
        ("release.iso", "the file does not match its SHA-256 checksum"),
        ("map.osm.pbf", "cannot connect to maps.example.org: Connection timed out"),
        ("driver.run", "the certificate of drivers.example.org has expired"),
    ] {
        let item = world.add(name, DownloadState::Failed, Some(800 * MB), 350 * MB);
        item.info.error = Some(error.into());
        describe(&mut item.info);
        let mut random = Random(3);
        item.run(6, 7 * MB, &mut random);
        item.rest();
    }
}
