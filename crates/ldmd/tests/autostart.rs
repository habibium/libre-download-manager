//! Clients that start the engine themselves. A binary of its own with a single
//! test, because the client finds the engine through environment variables.

mod support;

use std::collections::HashSet;
use std::thread;

use ldm_ipc::Client;
use ldm_ipc::protocol::{Empty, Info, List, Shutdown};
use support::*;

#[test]
fn clients_start_exactly_one_engine() {
    let home = Home::new();
    // SAFETY: nothing else runs in this process yet.
    unsafe {
        std::env::set_var("LDM_DAEMON", env!("CARGO_BIN_EXE_ldmd"));
        std::env::set_var("HOME", home.path());
    }
    let paths = home.paths();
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
    eventually("the end of the last engine", || !paths.socket.exists());
}
