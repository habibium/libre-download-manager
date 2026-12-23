use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use ldm_testserver::{Resource, content_for, sha256_file};

use crate::support::*;

#[test]
fn large_files_use_all_connections() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(8))).await;
        let content = content_for("/a.bin", 32 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(2 * MB));
        let id = t.add(file.url()).await;

        let running = t.wait(id, "8 connections", |info| info.connections == 8).await;
        assert_eq!((running.total, running.resumable), (Some(content.size), Some(true)));
        let info = t.delivers(id, content).await;
        assert_eq!(sha256_file(&info.path()).unwrap(), content.sha256());
        assert_eq!(t.files(), ["a.bin"]);
        assert_eq!(file.peak_connections(), 8);
        assert!(t.server.connections() >= 8);
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn small_files_use_one_connection() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/small.bin", 10 * KB);
        let id = t.add(file.url()).await;
        t.delivers(id, file.content()).await;
        assert_eq!(t.server.connections(), 1);
    });
}

#[test]
fn a_download_can_override_the_number_of_connections() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(8))).await;
        for connections in [1, 3] {
            let path = format!("/{connections}.bin");
            let content = content_for(&path, 12 * MB);
            let file = t.server.mount(&path, Resource::new(content).throttle(4 * MB));
            let id = t.add_request(request(file.url(), |r| r.connections = Some(connections))).await;
            t.delivers(id, content).await;
            assert_eq!(file.peak_connections(), connections as usize);
        }
    });
}

#[test]
fn changing_the_number_of_connections_never_exceeds_the_new_one() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(2))).await;
        let content = content_for("/a.bin", 24 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.wait(id, "2 connections", |info| info.connections == 2).await;
        t.engine.update_settings(patch(|s| s.connections = Some(6))).await.unwrap();
        file.update(|resource| resource.throttle = 4 * MB);
        t.delivers(id, content).await;
        assert!(file.peak_connections() <= 6, "{}", file.peak_connections());
    });
}

#[test]
fn fast_connections_take_over_from_a_slow_one() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 16 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(4 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) == 1 {
                resource.throttle = 50 * KB;
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;

        // Its original share of about 4 MB would take 80 s.
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 8.0, "took {elapsed} s");
        assert!(file.peak_connections() <= 4);
        let hits = file.hits();
        let slow = &hits[1];
        assert!(slow.sent < MB, "the slow connection delivered {} bytes", slow.sent);
        let stolen =
            hits.iter().filter(|hit| hit.started > slow.started && hit.offset > slow.offset).any(|hit| {
                let next = hits
                    .iter()
                    .map(|other| other.offset)
                    .filter(|offset| *offset > slow.offset + slow.sent)
                    .min();
                next == Some(hit.offset)
            });
        assert!(stolen, "{:?}", hits.iter().map(|hit| (hit.range(), hit.sent)).collect::<Vec<_>>());
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn offsets_beyond_4_gib() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(8))).await;
        let content = content_for("/a.bin", 6 << 30);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(2 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 10 * MB).await;
        let info = t.engine.pause(id).await.unwrap();
        assert_eq!(info.total, Some(content.size));

        let partial = tree(&t.downloads()).pop_first().unwrap();
        assert!(size_on_disk(&partial) < 100 * MB, "the partial file is not sparse");
        let mut partial = fs::File::open(partial).unwrap();
        // Without connections that have just begun.
        let begun = file.hits().into_iter().filter(|hit| hit.sent > MB);
        let far: Vec<_> = begun.map(|hit| hit.offset).filter(|offset| *offset > 4 << 30).collect();
        assert!(!far.is_empty());
        for offset in far {
            let mut bytes = vec![0; 100_000];
            partial.seek(SeekFrom::Start(offset)).unwrap();
            partial.read_exact(&mut bytes).unwrap();
            assert!(bytes == content.bytes(offset, offset + 100_000), "wrong data at {offset}");
        }
        // Windows deletes a file once nobody has it open any more.
        drop(partial);
        t.engine.cancel(id).await.unwrap();
        assert!(t.files().is_empty());
    });
}

#[cfg(unix)]
fn size_on_disk(path: &Path) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(&fs::metadata(path).unwrap()) * 512
}

#[cfg(windows)]
fn size_on_disk(path: &Path) -> u64 {
    use windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW;

    // Reports the full size of every file.
    if ldm_windows::is_wine() {
        return 0;
    }
    let (path, mut high) = (ldm_windows::text::wide_path(path).unwrap(), 0);
    // SAFETY: the path ends with a zero.
    let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &mut high) };
    u64::from(high) << 32 | u64::from(low)
}

#[test]
fn an_unthrottled_transfer_is_fast() {
    run_timed(async || {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", 200 * MB);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, file.content()).await;
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 10.0, "200 MB took {elapsed} s");
    });
}
