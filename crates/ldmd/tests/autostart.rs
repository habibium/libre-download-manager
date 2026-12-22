//! Clients that start the engine themselves. A binary of its own with a single
//! test, because the client finds the engine through environment variables.

mod support;

use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::Client;
use ldm_ipc::protocol::{Empty, Info, List, Shutdown};
use support::*;

#[test]
fn clients_start_exactly_one_engine() {
    let home = Home::new();
    let paths = home.paths();
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        let daemon = std::path::absolute(env!("CARGO_BIN_EXE_ldmd")).unwrap();
        std::env::set_var("LDM_DAEMON", daemon);
        std::env::set_var("HOME", home.path());
        // Also keeps the engine from showing desktop notifications.
        std::env::set_var("LDM_STATE_DIR", &paths.state_dir);
        std::env::set_var("LDM_SOCKET", &paths.socket);
    }
    let mut seen = HashSet::new();
    for _ in 0..5 {
        let pids: HashSet<u32> = thread::scope(|scope| {
            let clients: Vec<_> = (0..10)
                .map(|_| {
                    scope.spawn(|| {
                        let mut client = Client::connect_or_start(&paths).unwrap();
                        let pid = call::<Info>(&mut client, Empty {}).pid;
                        call::<List>(&mut client, Empty {});
                        pid
                    })
                })
                .collect();
            clients.into_iter().map(|client| client.join().unwrap()).collect()
        });
        assert_eq!(pids.len(), 1, "{pids:?}");
        assert!(seen.insert(pids.into_iter().next().unwrap()), "the old engine is still there");
        // The next round starts while this engine is still shutting down.
        call::<Shutdown>(&mut Client::connect(&paths.socket).unwrap(), Empty {});
    }

    // Engines that lost the race to start must not take over once the user has quit.
    let quit = Instant::now();
    let mut returned = 0;
    while quit.elapsed() < Duration::from_secs(4) {
        if let Ok(mut client) = Client::connect(&paths.socket)
            && client.call::<Shutdown>(Empty {}).is_ok()
        {
            returned += 1;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(returned, 0, "engines appeared after the shutdown");
}
