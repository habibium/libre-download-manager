//! Serves the test resources for manual checks with browsers and the apps.

use std::error::Error;
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use ldm_testserver::{Body, Content, Etag, Framing, Overload, Ranges, Resource, TestServer, content_for};
use lexopt::prelude::*;

const KB: u64 = 1000;
const MB: u64 = 1000 * KB;
const GB: u64 = 1000 * MB;

const HELP: &str = "\
Usage: ldm-testserver [--port PORT] [--host ADDRESS]
       ldm-testserver --sha256 PATH

  --port PORT      port to listen on, 8800 by default
  --host ADDRESS   address to listen on, 127.0.0.1 by default
  --sha256 PATH    print the checksum of a file that the server offers
";

struct Entry {
    path: &'static str,
    note: &'static str,
    resource: Resource,
}

struct Section {
    title: &'static str,
    entries: Vec<Entry>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ldm-testserver: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut port = 8800;
    let mut host = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut parser = lexopt::Parser::from_env();
    while let Some(argument) = parser.next()? {
        match argument {
            Short('p') | Long("port") => port = parser.value()?.parse()?,
            Long("host") => host = parser.value()?.parse()?,
            Long("sha256") => return print_checksum(&parser.value()?.string()?),
            Short('h') | Long("help") => {
                print!("{HELP}");
                return Ok(());
            }
            other => return Err(other.unexpected().into()),
        }
    }

    // Lives as long as the process; the control pages refer to it.
    let server: &'static TestServer = Box::leak(Box::new(TestServer::bind(SocketAddr::new(host, port))?));
    let sections = sections(server.port());
    println!("Index: {}", server.url("/"));
    for entry in sections.iter().flat_map(|section| &section.entries) {
        println!("{:<44} {}", server.url(entry.path), entry.note);
    }
    let page = Resource::html(index(&sections)).header("Set-Cookie", "session=letmein; Path=/; HttpOnly");
    for entry in sections.into_iter().flat_map(|section| section.entries) {
        server.mount(entry.path, entry.resource);
    }
    server.mount("/", page);
    add_controls(server);
    loop {
        thread::park();
    }
}

fn print_checksum(path: &str) -> Result<(), Box<dyn Error>> {
    let entry = sections(0).into_iter().flat_map(|section| section.entries).find(|entry| entry.path == path);
    let entry = entry.ok_or("no such file")?;
    let Body::Generated(content) = entry.resource.body else { return Err("this is a page".into()) };
    println!("{}  {path}", content.sha256());
    Ok(())
}

fn add_controls(server: &'static TestServer) {
    let changing =
        server.mount("/changing.bin", Resource::new(content_for("/changing.bin", 100 * MB)).throttle(2 * MB));
    let version = AtomicU64::new(1);
    let control = |path: &str, action: Box<dyn Fn() + Send + Sync>| {
        server.mount(
            path,
            Resource::redirect(303, "/").method("POST").hook(move |request, _| {
                if request.method == "POST" {
                    action();
                }
            }),
        );
    };
    control(
        "/control/change",
        Box::new(move || {
            let version = version.fetch_add(1, Ordering::Relaxed);
            changing.replace(Content::new(version, 100 * MB + version));
        }),
    );
    control(
        "/control/cut",
        Box::new(|| {
            // After this response, otherwise the browser shows an error.
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(200));
                server.cut_connections();
            });
        }),
    );
    control(
        "/control/offline",
        Box::new(|| {
            thread::spawn(|| {
                thread::sleep(Duration::from_millis(200));
                server.set_offline(true);
                thread::sleep(Duration::from_secs(15));
                server.set_offline(false);
            });
        }),
    );
}

fn sections(port: u16) -> Vec<Section> {
    let file = |path: &'static str, size: u64, note: &'static str| Entry {
        path,
        note,
        resource: Resource::new(content_for(path, size)),
    };
    let entry = |path, size, note, change: &dyn Fn(Resource) -> Resource| {
        let mut entry = file(path, size, note);
        entry.resource = change(entry.resource);
        entry
    };
    let attachment = |path, disposition: &'static str, note| {
        entry(path, 3 * MB, note, &|resource| resource.disposition(disposition))
    };
    let page = |path, note, resource| Entry { path, note, resource };
    let mirror = |path, note, change: &dyn Fn(Resource) -> Resource| {
        let content = content_for("/mirrored.bin", 60 * MB);
        Entry { path, note, resource: change(Resource::new(content)) }
    };

    vec![
        Section {
            title: "Files",
            entries: vec![
                file("/plain.bin", 50 * MB, "50 MB, well-behaved"),
                file("/small.bin", 20 * KB, "20 KB"),
                file("/large.bin", 5 * GB, "5 GB"),
                file("/empty.bin", 0, "zero bytes, range requests yield 416"),
                entry("/slow.bin", 30 * MB, "30 MB, 300 KB/s per connection", &|r| r.throttle(300 * KB)),
                entry("/background.bin", 80 * MB, "80 MB, 500 KB/s per connection", &|r| {
                    r.throttle(500 * KB)
                }),
                entry("/no-range.bin", 30 * MB, "30 MB, 3 MB/s, no range support", &|r| {
                    r.ranges(Ranges::No).throttle(3 * MB)
                }),
                entry("/unknown-length.bin", 30 * MB, "30 MB, 3 MB/s, chunked, length not announced", &|r| {
                    r.unknown_length(Framing::Chunked).throttle(3 * MB)
                }),
                entry("/until-close.bin", 10 * MB, "10 MB, ends with the connection", &|r| {
                    r.unknown_length(Framing::UntilClose)
                }),
                entry(
                    "/gzip.txt",
                    2 * MB,
                    "2 MB, sent with Content-Encoding: gzip to clients that ask for it",
                    &|r| r.gzip().content_type("text/plain").disposition("attachment; filename=\"gzip.txt\""),
                ),
                entry(
                    "/changing.bin",
                    100 * MB,
                    "100 MB, 2 MB/s per connection, can be replaced below",
                    &|r| r,
                ),
            ],
        },
        Section {
            title: "Mirrors",
            entries: vec![
                mirror("/mirrored.bin", "60 MB, 3.5 MB/s in total. The next four are mirrors of it", &|r| {
                    r.bandwidth(3500 * KB)
                }),
                mirror("/mirror-a.bin", "1.8 MB/s in total", &|r| r.bandwidth(1800 * KB)),
                mirror("/mirror-b.bin", "1.8 MB/s in total", &|r| r.bandwidth(1800 * KB)),
                mirror("/mirror-slow.bin", "20 KB/s in total", &|r| r.bandwidth(20 * KB)),
                mirror("/mirror-damaged.bin", "the second half is damaged, 1.8 MB/s in total", &|r| {
                    r.bandwidth(1800 * KB).damage(30 * MB..60 * MB)
                }),
                entry("/digest.bin", 10 * MB, "announces its checksum", &Resource::digest),
                entry("/damaged.bin", 10 * MB, "announces a checksum that it does not match", &|r| {
                    r.damage(MB..2 * MB).digest()
                }),
            ],
        },
        Section {
            title: "Access",
            entries: vec![
                entry("/cookie.bin", 5 * MB, "needs the HttpOnly cookie that this page sets", &|r| {
                    r.require("Cookie", "session=letmein")
                }),
                entry("/referrer.bin", 5 * MB, "needs a Referer header", &|r| {
                    r.hook(|request, resource| {
                        if request.header("referer").is_none() {
                            *resource = resource.clone().fail(403, 1);
                        }
                    })
                }),
                entry("/limited.bin", 30 * MB, "at most 2 connections, 503 for more, 1 MB/s each", &|r| {
                    r.max_connections(2, Overload::Unavailable).throttle(MB)
                }),
            ],
        },
        Section {
            title: "Redirects",
            entries: vec![
                page("/redirect", "302 to /plain.bin", Resource::redirect(302, "/plain.bin")),
                page("/redirect-chain", "three hops to /plain.bin", Resource::redirect(301, "redirect-two")),
                page("/redirect-two", "two hops to /plain.bin", Resource::redirect(307, "/redirect")),
                page(
                    "/redirect-host",
                    "to /plain.bin on localhost, another origin than 127.0.0.1",
                    Resource::redirect(302, format!("http://localhost:{port}/plain.bin")),
                ),
                page("/redirect-loop", "never ends", Resource::redirect(302, "/redirect-loop")),
            ],
        },
        Section {
            title: "File names",
            entries: vec![
                attachment("/name-plain", "attachment; filename=report.pdf", "report.pdf"),
                attachment(
                    "/name-quoted",
                    r#"attachment; filename="annual \"final\" report 2026.pdf""#,
                    "quotes and spaces",
                ),
                attachment(
                    "/name-unicode",
                    "attachment; filename=\"fallback.zip\"; filename*=UTF-8''%E0%A6%AC%E0%A6%BE%E0%A6%82%E0%A6%B2%E0%A6%BE%20na%C3%AFve%20%E2%98%95.zip",
                    "বাংলা naïve ☕.zip",
                ),
                attachment(
                    "/name-evil",
                    r#"attachment; filename="../../.config/evil.sh""#,
                    "tries to leave the folder",
                ),
                file("/caf%C3%A9%20menu.bin", 3 * MB, "“café menu.bin” from the URL"),
            ],
        },
        Section {
            title: "Trouble",
            entries: vec![
                entry("/drops.bin", 40 * MB, "every connection breaks after 2 MB", &|r| {
                    r.drop_after(2 * MB, u32::MAX).throttle(4 * MB)
                }),
                entry("/stalls.bin", 20 * MB, "the first two connections stop after 1 MB", &|r| {
                    r.stall_after(MB, 2)
                }),
                entry("/busy.bin", 10 * MB, "503 with Retry-After for the first two requests", &|r| {
                    r.fail_with_retry_after(503, 2, 2)
                }),
                entry("/no-etag.bin", 30 * MB, "neither ETag nor Last-Modified, 1 MB/s", &|r| {
                    r.etag(Etag::None).no_last_modified().throttle(MB)
                }),
                entry("/error-403.bin", MB, "always 403", &|r| r.fail(403, u32::MAX)),
                entry("/error-404.bin", MB, "always 404", &|r| r.fail(404, u32::MAX)),
                entry("/error-500.bin", MB, "always 500", &|r| r.fail(500, u32::MAX)),
            ],
        },
        Section {
            title: "Forms",
            entries: vec![entry("/export", 2 * MB, "only answers POST; use the button", &|r| {
                r.method("POST").disposition("attachment; filename=\"export.csv\"").content_type("text/csv")
            })],
        },
    ]
}

fn index(sections: &[Section]) -> String {
    let mut lists = String::new();
    for section in sections {
        let _ = write!(lists, "<h2>{}</h2>\n<ul>\n", section.title);
        for entry in &section.entries {
            let link = if entry.path == "/export" {
                "<form method=\"post\" action=\"/export\"><input type=\"hidden\" name=\"format\" value=\"csv\">\
                 <button>Export</button></form>"
                    .to_owned()
            } else {
                format!("<a href=\"{0}\">{0}</a>", entry.path)
            };
            let _ = writeln!(lists, "<li>{link} <span>{}</span></li>", entry.note);
        }
        lists.push_str("</ul>\n");
    }
    include_str!("index.html").replace("{{lists}}", &lists)
}
