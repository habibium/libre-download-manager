//! Stands in for yt-dlp, FFmpeg and QuickJS, depending on the name it is called by. What it does is in the
//! query of the address, and every call leaves a file in `calls` next to it.

use std::collections::HashMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use url::Url;

const CHUNK: u64 = 10_000;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

fn main() {
    let arguments: Vec<String> = env::args().collect();
    let program = PathBuf::from(&arguments[0]);
    let name = program.file_stem().unwrap().to_str().unwrap().to_owned();
    if arguments.get(1).is_some_and(|argument| argument == "sleep") {
        return sleep(Duration::from_secs(600));
    }
    match name.as_str() {
        "ffmpeg" => ffmpeg(&arguments),
        "qjs" => println!("QuickJS-ng version 0.19.0\nusage: qjs"),
        _ => yt_dlp(&program, &arguments),
    }
}

/// Copies its input, so that tests can tell what it was.
fn ffmpeg(arguments: &[String]) {
    if arguments[1] == "-version" {
        return println!("ffmpeg version n8.1.2 Copyright (c) 2000-2026 the FFmpeg developers");
    }
    let input = arguments.iter().position(|argument| argument == "-i").unwrap() + 1;
    let content = fs::read(&arguments[input]).unwrap();
    if content.starts_with(b"broken") {
        eprintln!("Invalid data found when processing input");
        exit(1);
    }
    fs::write(arguments.last().unwrap(), [b"repaired:", content.as_slice()].concat()).unwrap();
}

struct Call<'a> {
    program: &'a Path,
    arguments: &'a [String],
    wishes: HashMap<String, String>,
    /// How often this address was asked for before.
    attempt: u64,
}

impl Call<'_> {
    fn option(&self, name: &str) -> Option<&str> {
        let position = self.arguments.iter().position(|argument| argument == name)?;
        self.arguments.get(position + 1).map(String::as_str)
    }

    fn wish(&self, name: &str) -> Option<&str> {
        self.wishes.get(name).map(String::as_str)
    }

    fn number(&self, name: &str) -> Option<u64> {
        self.wish(name)?.parse().ok()
    }

    /// Of the template that begins with `stage`, what comes before the first field.
    fn mark(&self, stage: &str) -> String {
        let template = self.arguments.iter().find_map(|argument| argument.strip_prefix(stage)).unwrap();
        template.split('%').next().unwrap().to_owned()
    }
}

#[expect(clippy::zombie_processes, reason = "whether it is left behind is what tests look at")]
fn yt_dlp(program: &Path, arguments: &[String]) {
    let home = program.parent().unwrap();
    if arguments.last().is_some_and(|argument| argument == "--version") {
        let version = fs::read_to_string(home.join("version"));
        return println!("{}", version.as_deref().unwrap_or("9999.01.01").trim());
    }
    let position = arguments.iter().position(|argument| argument == "--batch-file").unwrap();
    let address = fs::read_to_string(&arguments[position + 1]).unwrap();
    let url = Url::parse(address.trim()).unwrap();
    let wishes = url.query_pairs().into_owned().collect();
    let mut call = Call { program, arguments, wishes, attempt: 0 };
    call.attempt = record(home, &call, address.trim());

    if call.wish("child").is_some() {
        let child = Command::new(program).arg("sleep").spawn().unwrap();
        fs::write(home.join("calls").join(format!("child-{}", child.id())), "").unwrap();
    }
    if let Some(megabytes) = call.number("noise") {
        // Not on the stack: on Windows, that is all of it.
        let line = vec![b'x'; 1_000_000];
        let mut output = std::io::stdout().lock();
        (0..megabytes).for_each(|_| output.write_all(&line).unwrap());
        output.write_all(b"\n").unwrap();
        eprintln!("{}", "WARNING: noise ".repeat(10_000));
    }
    if call.wish("needs") == Some("login") && call.option("--cookies").is_none() {
        fail("[fake] 1: Sign in to confirm your age. This video may be inappropriate for some users.");
    }
    if let Some(error) = call.wish("error")
        && call.attempt < call.number("times").unwrap_or(u64::MAX)
    {
        fail(error);
    }
    if call.wish("outdated").is_some_and(|version| {
        fs::read_to_string(home.join("version")).is_ok_and(|own| own.trim() == version)
    }) {
        fail(
            "[fake] 1: Unable to extract title; please report this issue on  https://github.com/yt-dlp/yt-dlp",
        );
    }
    if call.wish("hang") == Some("page") {
        sleep(Duration::from_secs(600));
    }
    if arguments.iter().any(|argument| argument == "--dump-single-json") {
        return println!("{}", page(&call, &url));
    }
    download(&call);
}

/// Returns how many calls there were for this address.
fn record(home: &Path, call: &Call<'_>, address: &str) -> u64 {
    let calls = home.join("calls");
    fs::create_dir_all(&calls).unwrap();
    let known = |entry: &fs::DirEntry| {
        let content = fs::read_to_string(entry.path()).unwrap_or_default();
        serde_json::from_str::<Value>(&content).is_ok_and(|other| other["address"] == address)
    };
    let attempt = fs::read_dir(&calls).unwrap().flatten().filter(known).count() as u64;
    let environment: HashMap<String, String> = env::vars().collect();
    let content = json!({
        "address": address,
        "arguments": &call.arguments[1..],
        "environment": environment,
        "cookies": call.option("--cookies").map(|file| fs::read_to_string(file).unwrap()),
        "pid": std::process::id(),
    });
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let new = calls.join(format!(".{time}"));
    fs::write(&new, content.to_string()).unwrap();
    fs::rename(new, calls.join(format!("{time:030}"))).unwrap();
    attempt
}

fn fail(message: &str) -> ! {
    eprintln!("ERROR: {message}");
    exit(1);
}

/// `parts` is a list such as `137:200000,251:50000`.
fn parts(call: &Call<'_>) -> Vec<(String, u64)> {
    let parts = call.wish("parts").unwrap_or("137:200000,251:50000");
    parts
        .split(',')
        .map(|part| part.split_once(':').unwrap())
        .map(|(id, size)| (id.to_owned(), size.parse().unwrap()))
        .collect()
}

fn page(call: &Call<'_>, url: &Url) -> Value {
    if let Some(page) = call.wish("json") {
        return serde_json::from_str(page).unwrap();
    }
    json!({
        "title": call.wish("title").unwrap_or("A video"),
        "extractor_key": "Fake",
        "webpage_url_domain": "fake.example",
        "webpage_url": url.as_str(),
        "duration": 60,
        "thumbnail": call.wish("thumbnail"),
        "formats": [
            { "format_id": "251", "vcodec": "none", "acodec": "opus", "filesize": 50_000 },
            { "format_id": "137", "vcodec": "avc1", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "filesize": 200_000 },
        ],
    })
}

fn say(line: &str) {
    let mut output = std::io::stdout().lock();
    let _ = writeln!(output, "{line}");
    let _ = output.flush();
}

fn download(call: &Call<'_>) {
    listen();
    let is_live = call.wish("live").is_some();
    let mp3 = call.option("--audio-format").is_some();
    let extension = call.wish("ext").unwrap_or("mp4");
    let base = call.option("--output").unwrap().strip_suffix("%(ext)s").unwrap().to_owned();
    if is_live && call.option("--match-filters").is_some_and(|filter| filter.contains("!is_live")) {
        return say("[download] A video does not pass filter (!is_live), skipping ..");
    }
    let ids = match (call.attempt, call.wish("then")) {
        (_, Some("others")) => vec![(call.attempt.to_string(), 300_000)],
        (1.., Some(then)) => then
            .split(',')
            .map(|part| part.split_once(':').unwrap())
            .map(|(id, size)| (id.to_owned(), size.parse().unwrap()))
            .collect(),
        _ => parts(call),
    };
    let (mark, progress_mark) = (call.mark("before_dl:"), call.mark("download:"));
    let (step_mark, file_mark) = (call.mark("postprocess:"), call.mark("after_move:"));
    let format = |(id, size): &(String, u64)| {
        let is_sound = ids.len() > 1 && *id == ids.last().unwrap().0;
        let sizes = if call.wish("unsized").is_some() { Value::Null } else { json!(size) };
        json!({
            "format_id": id, "filesize": sizes, "protocol": if call.wish("fragments").is_some() { "m3u8_native" } else { "https" },
            "vcodec": if is_sound { "none" } else { "vp9" }, "acodec": if is_sound || ids.len() == 1 { "opus" } else { "none" },
            "height": 1080, "width": 1920, "fps": 60,
        })
    };
    let mut facts = json!({
        "title": call.wish("title").unwrap_or("A video"), "channel": "Someone", "extractor_key": "Fake",
        "webpage_url_domain": "fake.example", "duration": 60, "is_live": is_live, "ext": extension,
    });
    let formats: Vec<Value> = ids.iter().map(format).collect();
    if let [only] = &formats[..] {
        facts.as_object_mut().unwrap().extend(only.as_object().unwrap().clone());
    }
    say("[fake] 1: Downloading webpage");
    say(&format!("{mark}{facts} {}", if formats.len() > 1 { json!(formats) } else { json!(null) }));
    if is_live {
        return record_live(call, &base, extension, &file_mark);
    }
    let mut files = Vec::new();
    for (id, size) in &ids {
        let path =
            if ids.len() > 1 { format!("{base}f{id}.{extension}") } else { format!("{base}{extension}") };
        load(call, &path, id, *size, &progress_mark);
        files.push(path);
    }
    if call.wish("hang") == Some("join") {
        say(&format!("{step_mark}{}", json!({ "status": "started", "postprocessor": "Merger" })));
        sleep(Duration::from_secs(600));
    }
    if call.wish("unjoinable").is_some() {
        say(&format!("{step_mark}{}", json!({ "status": "started", "postprocessor": "Merger" })));
        fail("Postprocessing: Conversion failed!");
    }
    let step = if mp3 { "ExtractAudio" } else { "Merger" };
    say(&format!("{step_mark}{}", json!({ "status": "started", "postprocessor": step })));
    sleep(Duration::from_millis(call.number("join").unwrap_or(50)));
    let result = format!("{base}{}", if mp3 { "mp3" } else { extension });
    let content: Vec<u8> = files.iter().flat_map(|file| fs::read(file).unwrap()).collect();
    files.iter().for_each(|file| fs::remove_file(file).unwrap());
    fs::write(&result, content).unwrap();
    say(&format!("{step_mark}{}", json!({ "status": "finished", "postprocessor": step })));
    say(&format!("{file_mark}{}", json!(call.wish("elsewhere").unwrap_or(&result))));
}

/// Every byte depends on its place, so that a wrong continuation is noticed.
fn content(id: &str, start: u64, end: u64) -> Vec<u8> {
    let seed = u64::from(id.bytes().fold(7u8, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte)));
    (start..end).map(|offset| ((offset * 7 + offset / 251 + seed) % 251) as u8).collect()
}

fn load(call: &Call<'_>, path: &str, id: &str, size: u64, mark: &str) {
    let report = |fields: Value| say(&format!("{mark}{} {fields}", json!({ "format_id": id })));
    if fs::metadata(path).is_ok() {
        return report(json!({ "status": "finished", "total_bytes": size }));
    }
    let part = format!("{path}.part");
    let mut file = OpenOptions::new().append(true).create(true).open(&part).unwrap_or_else(|error| {
        fail(&format!("unable to open for writing: {error}"));
    });
    let start = file.metadata().unwrap().len();
    let calls = call.program.parent().unwrap().join("calls");
    fs::write(calls.join(format!("start-{id}-{start}")), "").unwrap();
    let rate = call.option("--limit-rate").map_or(u64::MAX, |rate| rate.parse().unwrap());
    let rate = rate.min(call.number("rate").unwrap_or(20_000_000));
    let (began, mut offset) = (Instant::now(), start);
    while offset < size {
        if call.wish("odd").is_some() {
            say("\r\u{1b}[31m 50% \u{0}");
            say(&format!(
                "{mark}{{\"format_id\": \"{id}\"}} {{\"status\": \"downloading\", \"downloaded_bytes\": NaN}}"
            ));
            say(mark);
            say(&format!("{mark}[] 7"));
            eprint!("frame= 1\rframe= 2\r");
        }
        if call.number("die").is_some_and(|at| offset >= at)
            && call.attempt < call.number("times").unwrap_or(1)
        {
            exit(1);
        }
        if call.wish("hang") == Some("data") && offset > start {
            sleep(Duration::from_secs(600));
        }
        let end = (offset + CHUNK).min(size);
        file.write_all(&content(id, offset, end)).unwrap();
        offset = end;
        report(json!({ "status": "downloading", "downloaded_bytes": offset, "total_bytes": size }));
        let due = Duration::from_secs_f64((offset - start) as f64 / rate as f64);
        while began.elapsed() < due {
            if INTERRUPTED.load(Ordering::Relaxed) {
                fail("Interrupted by user");
            }
            sleep(due.saturating_sub(began.elapsed()).min(Duration::from_millis(10)));
        }
    }
    drop(file);
    fs::rename(part, path).unwrap();
    report(json!({ "status": "finished", "downloaded_bytes": size, "total_bytes": size }));
}

fn record_live(call: &Call<'_>, base: &str, extension: &str, mark: &str) {
    let path = format!("{base}{extension}.part");
    let mut file = File::create(&path).unwrap();
    if call.wish("live") == Some("broken") {
        file.write_all(b"broken").unwrap();
    }
    let ends = call.number("ends").unwrap_or(u64::MAX);
    for round in 0..ends {
        if INTERRUPTED.load(Ordering::Relaxed) {
            break;
        }
        let _ = file.write_all(&content("live", round * 1000, (round + 1) * 1000));
        eprint!("size= {round}kB time=00:00:01\r");
        sleep(Duration::from_millis(20));
    }
    drop(file);
    let result = format!("{base}{extension}");
    fs::rename(path, &result).unwrap();
    say(&format!("{mark}{}", json!(result)));
}

#[cfg(unix)]
fn listen() {
    extern "C" fn interrupted(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }
    let handler = interrupted as *const () as libc::sighandler_t;
    // SAFETY: the handler only sets a flag.
    unsafe { libc::signal(libc::SIGINT, handler) };
}

#[cfg(not(unix))]
fn listen() {}
