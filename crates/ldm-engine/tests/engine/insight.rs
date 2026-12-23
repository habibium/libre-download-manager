use std::time::Duration;

use ldm_engine::types::{MAP_CELLS, SourceState};
use ldm_testserver::{Content, Resource};
use tokio::time::sleep;

use crate::support::*;

#[test]
fn details_show_what_is_going_on() {
    run(async {
        let f = Fixture::new().await;
        let content = Content::new(7, 40 * MB);
        let file = f.server.mount("/file.bin", Resource::new(content).throttle(FAST / 8));
        let id = f.add(file.url()).await;
        f.wait(id, "all connections", |info| info.connections == 8 && info.downloaded > 20 * MB).await;
        eventually("two samples", || f.engine.details(id).unwrap().speed_history.len() >= 2).await;

        let details = f.engine.details(id).unwrap();
        assert_eq!(details.map.len(), MAP_CELLS);
        assert_eq!(details.map[0], 100, "the beginning is there");
        assert!(details.map.iter().any(|&cell| cell < 100));
        let mean = details.map.iter().map(|&cell| u64::from(cell)).sum::<u64>() / MAP_CELLS as u64;
        assert!((40..=99).contains(&mean), "{mean} % on average");
        assert!(details.connections.len() >= 6, "{:#?}", details.connections);
        for part in &details.connections {
            assert!(part.start <= part.position && part.position < part.end && part.end <= content.size);
        }
        assert_eq!(details.sources.len(), 1);
        assert_eq!(
            (details.sources[0].host.as_str(), details.sources[0].state),
            ("127.0.0.1", SourceState::Active)
        );
        assert!(details.speed_history.iter().any(|&speed| speed > MB));

        f.delivers(id, content).await;
        let details = f.engine.details(id).unwrap();
        assert_eq!(details.map, [100; MAP_CELLS]);
        assert!(details.connections.is_empty());
        assert_eq!(details.sources[0].state, SourceState::Idle);
        assert!(details.average_speed > MB && details.peak_speed >= details.average_speed);
        assert!(details.active_seconds >= 2);
        assert!(f.engine.details(99).is_err());
    });
}

#[test]
fn an_unknown_length_has_no_map() {
    run(async {
        let f = Fixture::new().await;
        let resource =
            Resource::new(Content::new(1, 3 * MB)).unknown_length(ldm_testserver::Framing::Chunked);
        let id = f.add(f.server.mount("/a", resource.throttle(MB)).url()).await;
        f.progress(id, MB).await;
        assert!(f.engine.details(id).unwrap().map.is_empty());
        f.completed(id).await;
        assert_eq!(f.engine.details(id).unwrap().map, [100; MAP_CELLS]);
    });
}

#[test]
fn statistics_add_up_and_survive_a_restart() {
    run(async {
        let mut f = Fixture::new().await;
        assert_eq!(f.engine.stats().await.total_downloaded, 0);
        let slow = f.server.mount("/slow", Resource::new(Content::new(1, 8 * MB)).throttle(FAST / 20));
        let (small, slow) = (f.add(f.server.file("/small", MB).url()).await, f.add(slow.url()).await);
        f.completed(small).await;
        f.wait(slow, "progress", |info| info.downloaded > 6 * MB).await;
        assert!(f.engine.stats().await.speed > 0);
        f.completed(slow).await;
        // The last measurement comes up to a second later.
        sleep(Duration::from_millis(1500)).await;

        let stats = f.engine.stats().await;
        assert_eq!((stats.total_downloaded, stats.total_files), (9 * MB, 2));
        assert_eq!(stats.hours.iter().map(|hour| hour.downloaded).sum::<u64>(), 9 * MB);
        assert_eq!(stats.hours.iter().map(|hour| hour.files).sum::<u32>(), 2);
        assert_eq!(stats.speed, 0);
        assert!(stats.speed_history.iter().any(|&speed| speed > MB));
        assert!(stats.free_space.is_some_and(|free| free > 0));
        f.restart().await;
        let again = f.engine.stats().await;
        assert_eq!((again.total_downloaded, again.total_files, again.hours), (9 * MB, 2, stats.hours));
    });
}

#[test]
fn a_download_from_the_browser_counts_as_well() {
    run(async {
        let f = Fixture::with(patch(|p| p.speed_limit = Some(4 * MB))).await;
        let file = f.server.file("/a.bin", 12 * MB);
        let id = f.add_request(request(file.url(), |r| r.verify = true)).await;
        f.completed(id).await;
        sleep(Duration::from_millis(1500)).await;
        let (details, stats) = (f.engine.details(id).unwrap(), f.engine.stats().await);
        assert!(details.speed_history.len() >= 2 && details.peak_speed > MB, "{details:?}");
        assert_eq!((stats.total_downloaded, stats.total_files), (12 * MB, 1));
    });
}
