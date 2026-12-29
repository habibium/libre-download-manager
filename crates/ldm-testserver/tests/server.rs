use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use ldm_testserver::{Content, Etag, Framing, Overload, Ranges, Resource, TestServer, content_for};

struct Reply {
    status: u16,
    headers: Vec<(String, Vec<u8>)>,
    /// Without chunk framing.
    body: Vec<u8>,
    /// The body ended where the headers said it would.
    complete: bool,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.raw_header(name).map(|value| std::str::from_utf8(value).unwrap())
    }

    fn raw_header(&self, name: &str) -> Option<&[u8]> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_slice())
    }
}

fn connect(server: &TestServer) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream
}

fn send(stream: &mut TcpStream, method: &str, path: &str, headers: &[(&str, &str)]) {
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: test\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).unwrap();
}

fn read_head(stream: &mut TcpStream) -> Option<Reply> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return None,
        }
    }
    let mut lines = head.split(|byte| *byte == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let status = std::str::from_utf8(&lines.next()?[9..12]).unwrap().parse().unwrap();
    let headers = lines
        .filter_map(|line| {
            let colon = line.iter().position(|byte| *byte == b':')?;
            Some((String::from_utf8(line[..colon].to_vec()).unwrap(), line[colon + 2..].to_vec()))
        })
        .collect();
    Some(Reply { status, headers, body: Vec::new(), complete: false })
}

fn read_line(stream: &mut TcpStream) -> Option<String> {
    let mut line = Vec::new();
    while !line.ends_with(b"\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).ok()?;
        line.push(byte[0]);
    }
    Some(String::from_utf8(line).unwrap().trim_end().to_owned())
}

fn read_reply(stream: &mut TcpStream) -> Option<Reply> {
    let mut reply = read_head(stream)?;
    if reply.header("transfer-encoding") == Some("chunked") {
        while let Some(line) = read_line(stream) {
            let length = usize::from_str_radix(line.split(';').next().unwrap(), 16).unwrap();
            let start = reply.body.len();
            reply.body.resize(start + length, 0);
            if stream.read_exact(&mut reply.body[start..]).is_err() {
                break;
            }
            assert_eq!(read_line(stream).as_deref(), Some(""));
            if length == 0 {
                reply.complete = true;
                break;
            }
        }
    } else if let Some(length) = reply.header("content-length") {
        let length: u64 = length.parse().unwrap();
        let _ = stream.take(length).read_to_end(&mut reply.body);
        reply.complete = reply.body.len() as u64 == length;
    } else {
        reply.complete = stream.read_to_end(&mut reply.body).is_ok();
    }
    Some(reply)
}

fn get(server: &TestServer, path: &str, headers: &[(&str, &str)]) -> Reply {
    try_get(server, path, headers).expect("no response")
}

fn try_get(server: &TestServer, path: &str, headers: &[(&str, &str)]) -> Option<Reply> {
    let mut stream = connect(server);
    send(&mut stream, "GET", path, headers);
    read_reply(&mut stream)
}

#[test]
fn whole_file_and_keep_alive() {
    let server = TestServer::start_blocking();
    let file = server.file("/a.bin", 300_000);
    let mut stream = connect(&server);
    for _ in 0..2 {
        send(&mut stream, "GET", "/a.bin?token=1", &[]);
        let reply = read_reply(&mut stream).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.header("accept-ranges"), Some("bytes"));
        assert!(reply.body == file.content().bytes(0, 300_000));
    }
    send(&mut stream, "HEAD", "/a.bin", &[]);
    assert_eq!(read_head(&mut stream).unwrap().header("content-length"), Some("300000"));

    let hits = file.hits();
    assert_eq!(hits.len(), 3);
    assert_eq!(server.connections(), 1);
    assert_eq!((hits[0].connection, hits[2].connection), (1, 1));
    assert_eq!((hits[0].status, hits[0].sent), (200, 300_000));
    assert_eq!(hits[0].request.query.as_deref(), Some("token=1"));
    assert_eq!((hits[2].request.method.as_str(), hits[2].sent), ("HEAD", 0));
    assert_eq!((file.sent(), file.peak_connections()), (600_000, 1));
    assert_eq!(get(&server, "/nothing", &[]).status, 404);
}

#[test]
fn ranges() {
    let server = TestServer::start_blocking();
    let file = server.file("/a.bin", 200_000);
    let content = file.content();

    let reply = get(&server, "/a.bin", &[("Range", "bytes=1000-150000")]);
    assert_eq!((reply.status, reply.header("content-range")), (206, Some("bytes 1000-150000/200000")));
    assert!(reply.body == content.bytes(1000, 150_001));
    let hit = &file.hits()[0];
    assert_eq!((hit.offset, hit.range()), (1000, Some((1000, Some(150_000)))));

    let reply = get(&server, "/a.bin", &[("Range", "bytes=-10")]);
    assert_eq!(reply.header("content-range"), Some("bytes 199990-199999/200000"));
    let reply = get(&server, "/a.bin", &[("Range", "bytes=200000-")]);
    assert_eq!((reply.status, reply.header("content-range")), (416, Some("bytes */200000")));

    file.update(|resource| resource.ranges = Ranges::Shifted(100));
    let reply = get(&server, "/a.bin", &[("Range", "bytes=1000-1999")]);
    assert_eq!((reply.status, reply.header("content-range")), (206, Some("bytes 900-1899/200000")));
    assert!(reply.body == content.bytes(900, 1900));

    file.update(|resource| resource.ranges = Ranges::WrongTotal(5));
    let reply = get(&server, "/a.bin", &[("Range", "bytes=0-9")]);
    assert_eq!(reply.header("content-range"), Some("bytes 0-9/5"));
    file.update(|resource| resource.ranges = Ranges::Unlabelled);
    let reply = get(&server, "/a.bin", &[("Range", "bytes=0-9")]);
    assert_eq!((reply.status, reply.header("content-range")), (206, None));

    file.update(|resource| resource.ranges = Ranges::Capped(50));
    let reply = get(&server, "/a.bin", &[("Range", "bytes=100-")]);
    assert_eq!((reply.status, reply.header("content-range")), (206, Some("bytes 100-149/200000")));
    assert!(reply.body == content.bytes(100, 150));
    file.update(|resource| resource.ranges = Ranges::UnknownTotal);
    let reply = get(&server, "/a.bin", &[("Range", "bytes=0-9")]);
    assert_eq!(reply.header("content-range"), Some("bytes 0-9/*"));

    for (ranges, advertised) in [(Ranges::No, "none"), (Ranges::Ignored, "bytes")] {
        file.update(|resource| resource.ranges = ranges);
        let reply = get(&server, "/a.bin", &[("Range", "bytes=0-9")]);
        assert_eq!((reply.status, reply.header("accept-ranges")), (200, Some(advertised)));
        assert_eq!(reply.body.len(), 200_000);
    }
}

#[test]
fn empty_files() {
    let server = TestServer::start_blocking();
    let file = server.file("/empty", 0);
    let reply = get(&server, "/empty", &[]);
    assert_eq!((reply.status, reply.header("content-length")), (200, Some("0")));
    let reply = get(&server, "/empty", &[("Range", "bytes=0-")]);
    assert_eq!((reply.status, reply.header("content-range")), (416, Some("bytes */0")));
    file.update(|resource| resource.empty_is_416 = false);
    assert_eq!(get(&server, "/empty", &[("Range", "bytes=0-")]).status, 200);
}

#[test]
fn unknown_length() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 500_000);
    server.mount("/chunked", Resource::new(content).unknown_length(Framing::Chunked));
    server.mount("/close", Resource::new(content).unknown_length(Framing::UntilClose));
    for path in ["/chunked", "/close"] {
        let reply = get(&server, path, &[("Range", "bytes=5-")]);
        assert_eq!((reply.status, reply.header("content-length")), (200, None));
        assert!(reply.complete);
        assert!(reply.body == content.bytes(0, content.size), "{path}");
    }
}

#[test]
fn validators() {
    let server = TestServer::start_blocking();
    let file = server.file("/a.bin", 1000);
    let reply = get(&server, "/a.bin", &[]);
    let etag = reply.header("etag").unwrap().to_owned();
    let modified = reply.header("last-modified").unwrap().to_owned();
    assert!(etag.starts_with('"'));

    let status =
        |condition: &str| get(&server, "/a.bin", &[("Range", "bytes=1-2"), ("If-Range", condition)]).status;
    assert_eq!(status(&etag), 206);
    assert_eq!(status(&modified), 206);
    assert_eq!(status(&format!("W/{etag}")), 200);
    assert_eq!(status("\"other\""), 200);

    file.replace(Content::new(99, 2000));
    assert_eq!(status(&etag), 200);
    assert_eq!(status(&modified), 200);
    let reply = get(&server, "/a.bin", &[]);
    assert!(reply.header("etag") != Some(&etag) && reply.header("last-modified") != Some(&modified));
    assert!(reply.body == Content::new(99, 2000).bytes(0, 2000));
    assert_eq!(get(&server, "/a.bin", &[("If-Match", &etag)]).status, 412);
    assert_eq!(get(&server, "/a.bin", &[("If-None-Match", reply.header("etag").unwrap())]).status, 304);

    file.update(|resource| resource.etag = Etag::Weak);
    let weak = file.resource().etag_value().unwrap();
    assert!(weak.starts_with("W/"));
    assert_eq!(status(&weak), 200);

    file.update(|resource| {
        resource.etag = Etag::None;
        resource.last_modified = None;
    });
    let reply = get(&server, "/a.bin", &[]);
    assert_eq!((reply.header("etag"), reply.header("last-modified")), (None, None));
}

#[test]
fn faults() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 100_000);
    server.mount("/drop", Resource::new(content).drop_after(30_000, 1));
    let reply = get(&server, "/drop", &[]);
    assert!(!reply.complete && reply.body == content.bytes(0, 30_000));
    assert!(get(&server, "/drop", &[]).complete);

    server.mount("/busy", Resource::new(content).fail_with_retry_after(503, 7, 2));
    for _ in 0..2 {
        let reply = get(&server, "/busy", &[]);
        assert_eq!((reply.status, reply.header("retry-after")), (503, Some("7")));
    }
    assert_eq!(get(&server, "/busy", &[]).status, 200);

    server.mount("/hang-up", Resource::new(content).hang_up(1));
    assert!(try_get(&server, "/hang-up", &[]).is_none());
    assert_eq!(get(&server, "/hang-up", &[]).status, 200);

    let stall = server.mount("/stall", Resource::new(content).stall_after(10_000, u32::MAX));
    let mut stream = connect(&server);
    send(&mut stream, "GET", "/stall", &[]);
    read_head(&mut stream).unwrap();
    let mut body = vec![0; 10_000];
    stream.read_exact(&mut body).unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    let error = stream.read(&mut body).unwrap_err().kind();
    assert!(matches!(error, ErrorKind::WouldBlock | ErrorKind::TimedOut), "{error}");
    assert_eq!(stall.active(), 1);
    drop(stream);
    assert_eq!(stall.active(), 0);
}

#[test]
fn throttle_applies_at_once() {
    let server = TestServer::start_blocking();
    let file = server.mount("/a", Resource::new(content_for("/a", 10_000_000)).throttle(400_000));
    let mut stream = connect(&server);
    let start = Instant::now();
    send(&mut stream, "GET", "/a", &[]);
    read_head(&mut stream).unwrap();
    let mut body = vec![0; 200_000];
    stream.read_exact(&mut body).unwrap();
    let elapsed = start.elapsed().as_secs_f64();
    assert!((0.4..0.7).contains(&elapsed), "{elapsed}");

    file.update(|resource| resource.throttle = 0);
    stream.read_exact(&mut vec![0; 9_800_000]).unwrap();
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn all_connections_share_the_bandwidth() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 200_000);
    server.mount("/a", Resource::new(content).bandwidth(1_000_000));
    let start = Instant::now();
    let readers = [0; 4].map(|_| {
        let mut stream = connect(&server);
        send(&mut stream, "GET", "/a", &[]);
        std::thread::spawn(move || read_reply(&mut stream).unwrap().body)
    });
    let whole = content.bytes(0, content.size);
    assert!(readers.into_iter().all(|reader| reader.join().unwrap() == whole));
    let elapsed = start.elapsed().as_secs_f64();
    assert!((0.6..1.2).contains(&elapsed), "{elapsed}");
}

#[test]
fn damaged_bytes_and_their_checksum() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 200_000);
    server.mount("/a", Resource::new(content).damage(70_000..70_010).digest());
    let mut expected = content.bytes(0, content.size);
    expected[70_000..70_010].iter_mut().for_each(|byte| *byte = !*byte);
    let reply = get(&server, "/a", &[]);
    assert!(reply.body == expected);
    assert_eq!(reply.header("Digest"), Some(format!("SHA-256={}", content.sha256_base64()).as_str()));
    let part = get(&server, "/a", &[("Range", "bytes=70005-80000")]);
    assert!(part.body == expected[70_005..=80_000]);
}

#[test]
fn delay_and_hook() {
    let server = TestServer::start_blocking();
    server.mount("/a", Resource::new(content_for("/a", 10)).delay(Duration::from_millis(300)));
    let start = Instant::now();
    assert_eq!(get(&server, "/a", &[]).status, 200);
    assert!(start.elapsed() >= Duration::from_millis(300));

    let file = server.mount(
        "/b",
        Resource::new(content_for("/b", 10)).hook(|request, resource| {
            if request.query.as_deref() == Some("bad") {
                *resource = resource.clone().fail(500, 1);
            }
        }),
    );
    assert_eq!(get(&server, "/b?bad", &[]).status, 500);
    assert_eq!(get(&server, "/b", &[]).status, 200);
    assert!(file.resource().failure.is_none());
}

#[test]
fn connection_limit() {
    for (overload, status) in [(Overload::Unavailable, Some(503)), (Overload::Close, None)] {
        let server = TestServer::start_blocking();
        let content = content_for("/a", 1_000_000);
        let file = server.mount("/a", Resource::new(content).max_connections(2, overload).throttle(100_000));
        let mut open: Vec<_> = (0..2)
            .map(|_| {
                let mut stream = connect(&server);
                send(&mut stream, "GET", "/a", &[]);
                read_head(&mut stream).unwrap();
                stream
            })
            .collect();
        assert_eq!(try_get(&server, "/a", &[]).map(|reply| reply.status), status);
        open.pop();
        file.update(|resource| resource.throttle = 0);
        assert_eq!(get(&server, "/a", &[]).status, 200);
        assert_eq!(file.peak_connections(), 3);
    }
}

#[test]
fn a_closed_connection_is_not_counted_even_if_the_next_one_follows_at_once() {
    let server = TestServer::start_blocking();
    let file = server.mount("/a", Resource::new(content_for("/a", 1_000_000)).throttle(50_000));
    for _ in 0..50 {
        let mut stream = connect(&server);
        send(&mut stream, "GET", "/a", &[]);
        read_head(&mut stream).unwrap();
    }
    assert_eq!(file.peak_connections(), 1);
}

#[test]
fn requirements_methods_and_redirects() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 10);
    server.mount("/cookie", Resource::new(content).require("Cookie", "a=1").require("Referer", "http://x/"));
    assert_eq!(get(&server, "/cookie", &[("Referer", "http://x/")]).status, 403);
    assert_eq!(get(&server, "/cookie", &[("Referer", "http://y/"), ("Cookie", "a=1")]).status, 403);
    assert_eq!(get(&server, "/cookie", &[("referer", "http://x/"), ("cookie", "b=2; a=1")]).status, 200);

    server.mount("/form", Resource::new(content).method("POST"));
    assert_eq!(get(&server, "/form", &[]).status, 405);
    let mut stream = connect(&server);
    stream
        .write_all(b"POST /form HTTP/1.1\r\nContent-Length: 5\r\n\r\na=b&cGET /nothing HTTP/1.1\r\n\r\n")
        .unwrap();
    assert_eq!(read_reply(&mut stream).unwrap().status, 200);
    assert_eq!(read_reply(&mut stream).unwrap().status, 404);
    assert_eq!(server.hits()[4].request.body, b"a=b&c");

    server.mount("/moved", Resource::redirect(307, "../elsewhere"));
    let reply = get(&server, "/moved", &[]);
    assert_eq!((reply.status, reply.header("location")), (307, Some("../elsewhere")));
}

#[test]
fn raw_names_and_encoding() {
    let server = TestServer::start_blocking();
    let content = content_for("/a", 100_000);
    let name = b"attachment; filename=\"a\0b\xff.bin\"";
    server.mount("/name", Resource::new(content).disposition(name));
    assert_eq!(get(&server, "/name", &[]).raw_header("content-disposition"), Some(name.as_slice()));

    server.mount("/gzip", Resource::new(content).gzip());
    let plain = get(&server, "/gzip", &[]);
    assert_eq!((plain.header("content-encoding"), plain.body.len()), (None, 100_000));
    let compressed = get(&server, "/gzip", &[("Accept-Encoding", "gzip, br")]);
    assert_eq!(compressed.header("content-encoding"), Some("gzip"));
    assert!(compressed.body.starts_with(&[0x1f, 0x8b, 8]) && compressed.body.len() > 100_000);
}

#[test]
fn cutting_and_offline() {
    let server = TestServer::start_blocking();
    let file = server.mount("/a", Resource::new(content_for("/a", 1_000_000)).throttle(100_000));
    server.file("/b", 10);
    let start = |path: &str| {
        let mut stream = connect(&server);
        send(&mut stream, "GET", path, &[]);
        read_head(&mut stream).unwrap();
        stream
    };
    let mut stream = start("/a");
    file.cut_connections();
    assert_eq!(stream.read_to_end(&mut Vec::new()).unwrap_err().kind(), ErrorKind::ConnectionReset);

    let mut streams = [start("/a"), start("/a")];
    file.close_connections(1);
    assert!(streams[0].read_to_end(&mut Vec::new()).unwrap() < 1_000_000);
    streams[1].read_exact(&mut [0; 20_000]).unwrap();
    assert_eq!(file.active(), 1);

    let mut idle = start("/b");
    idle.read_exact(&mut [0; 10]).unwrap();
    server.set_offline(true);
    assert_eq!(idle.read(&mut [0; 10]).unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert!(try_get(&server, "/b", &[]).is_none());
    server.set_offline(false);
    assert_eq!(get(&server, "/b", &[]).status, 200);
}

#[tokio::test]
async fn stops_when_dropped() {
    let server = TestServer::start().await;
    let port = server.port();
    drop(server);
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Windows lets two servers have the same one.
#[cfg(unix)]
#[tokio::test]
async fn a_port_that_is_taken() {
    let first = TestServer::start().await;
    assert!(TestServer::bind(first.address()).is_err());
}
