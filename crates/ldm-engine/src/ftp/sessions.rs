//! Sessions that are free. A login takes several steps, and many servers allow only a few of them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::session::{Place, Session};
use crate::net::{BoxedStream, is_public};
use crate::transport::Route;

const IDLE_TIMEOUT: Duration = Duration::from_secs(15);
/// For what the server says about the end of a file.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(3);
/// Until another login is tried instead of waiting for a session that settles.
const TAKE_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Sessions {
    shelves: Mutex<HashMap<Place, Shelf>>,
    changed: Notify,
}

#[derive(Default)]
struct Shelf {
    idle: Vec<(Instant, Session)>,
    /// Will be free in a moment.
    settling: usize,
    waiting: usize,
}

impl Shelf {
    fn is_empty(&self) -> bool {
        self.idle.is_empty() && self.settling == 0 && self.waiting == 0
    }
}

/// Counts somebody who waits, for as long as that takes.
struct Waiting<'a>(&'a Sessions, &'a Place);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.change(self.1, |shelf| shelf.waiting -= 1);
    }
}

impl Sessions {
    fn change<T>(&self, place: &Place, change: impl FnOnce(&mut Shelf) -> T) -> T {
        let mut shelves = self.shelves.lock().unwrap();
        if !shelves.contains_key(place) {
            shelves.insert(place.clone(), Shelf::default());
        }
        let shelf = shelves.get_mut(place).expect("inserted before");
        let result = change(shelf);
        if shelf.is_empty() {
            shelves.remove(place);
        }
        result
    }

    /// Waits for one that is about to become free, because another login might be one too many.
    pub async fn take(&self, place: &Place, route: &Route, generation: u64) -> Option<Session> {
        let give_up = Instant::now() + TAKE_TIMEOUT;
        loop {
            let changed = self.changed.notified();
            let mut changed = std::pin::pin!(changed);
            changed.as_mut().enable();
            let found = self.change(place, |shelf| {
                shelf.idle.retain(|(_, session)| session.generation == generation);
                let is_suitable = |(_, session): &(Instant, Session)| match session.way.address() {
                    Some(address) => {
                        !route.avoid.contains(&address) && (!route.public_only || is_public(address))
                    }
                    None => !route.public_only,
                };
                match shelf.idle.iter().rposition(is_suitable) {
                    Some(index) => Ok(Some(shelf.idle.remove(index).1)),
                    None if shelf.settling <= shelf.waiting => Ok(None),
                    None => {
                        shelf.waiting += 1;
                        Err(())
                    }
                }
            });
            match found {
                Ok(Some(mut session)) => {
                    if session.control.is_ready().await {
                        return Some(session);
                    }
                }
                Ok(None) => return None,
                Err(()) => {
                    let _waiting = Waiting(self, place);
                    if timeout_at(give_up, changed).await.is_err() {
                        return None;
                    }
                }
            }
        }
    }

    pub fn put(self: &Arc<Self>, session: Session) {
        let (place, since) = (session.place.clone(), Instant::now());
        self.change(&place, |shelf| shelf.idle.push((since, session)));
        self.changed.notify_waiters();
        let sessions = Arc::downgrade(self);
        let Ok(runtime) = Handle::try_current() else { return };
        runtime.spawn(async move {
            sleep(IDLE_TIMEOUT).await;
            if let Some(sessions) = sessions.upgrade() {
                sessions.change(&place, |shelf| shelf.idle.retain(|(other, _)| *other != since));
            }
        });
    }

    /// Takes back a session whose file nobody reads any more. With `data`, all of it has arrived, and only
    /// the end is still to come; otherwise the server learns of it from the closed connection.
    pub fn settle(self: &Arc<Self>, mut session: Session, data: Option<BoxedStream>) {
        let Ok(runtime) = Handle::try_current() else { return };
        self.change(&session.place, |shelf| shelf.settling += 1);
        let sessions = self.clone();
        runtime.spawn(async move {
            if let Some(mut data) = data {
                let _ = timeout(SETTLE_TIMEOUT, data.read(&mut [0; 1])).await;
            }
            let reply = session.control.reply_within(SETTLE_TIMEOUT).await;
            let place = session.place.clone();
            sessions.change(&place, |shelf| shelf.settling -= 1);
            if reply.is_ok_and(|reply| reply.code != 421) {
                sessions.put(session);
            } else {
                sessions.changed.notify_waiters();
            }
        });
    }
}
