//! The servers that a download gets its parts from, and how many connections each of them has.

mod growth;
mod quota;

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_types::{SourceRole, SourceState};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::Timing;
use crate::source::Source;
use crate::store::Remote;
use crate::transport::TransportError;
use growth::Growth;
use quota::Quota;

/// Connections before the first measurement.
const ORIGIN_LANES: usize = 4;
const MIRROR_LANES: usize = 2;
/// A mirror as slow as this, compared with the best source, only gets in the way.
const TOO_SLOW: f64 = 0.1;
/// A connection moves to another source only if it gains this factor there.
const WORTH_MOVING: f64 = 1.4;
/// So much slower than its siblings, a connection is replaced.
const LAGGING: f64 = 0.25;
/// How long a connection has to receive data before anybody judges it.
const LAGGING_AFTER: Duration = Duration::from_millis(2500);
const RATED_AFTER: Duration = Duration::from_millis(1500);
/// Doubles with every replacement at the same source.
const REPLACE_PAUSE: Duration = Duration::from_secs(3);
/// Until a mirror that was slow or failed gets another chance. Doubles every time.
const SECOND_CHANCE: Duration = Duration::from_secs(60);
/// Faults within `FAULT_MEMORY` that a mirror may have.
const MIRROR_FAULTS: usize = 3;
const FAULT_MEMORY: Duration = Duration::from_secs(60);

/// A connection's place at a source. The connection itself belongs to a worker.
pub(crate) struct Lane {
    pub member: usize,
    pub source: Arc<Source>,
    /// What the source says about the file.
    pub remote: Arc<Remote>,
    /// Goes beyond the assumed limit of the server.
    is_probe: bool,
    is_accepted: AtomicBool,
    /// The worker is to end soon.
    leave: AtomicBool,
    told_to_leave: Notify,
    activity: AtomicU8,
    received: AtomicU64,
    /// Bytes per second.
    speed: AtomicU64,
    address: Mutex<Option<IpAddr>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Activity {
    /// Waits for an answer.
    Asking,
    Receiving,
    /// Nothing is left to do for it.
    Idle,
}

impl Lane {
    fn new(member: usize, source: Arc<Source>, remote: Arc<Remote>, is_probe: bool) -> Self {
        Self {
            member,
            source,
            remote,
            is_probe,
            is_accepted: AtomicBool::new(false),
            leave: AtomicBool::new(false),
            told_to_leave: Notify::new(),
            activity: AtomicU8::new(Activity::Asking as u8),
            received: AtomicU64::new(0),
            speed: AtomicU64::new(0),
            address: Mutex::new(None),
        }
    }

    pub fn is_leaving(&self) -> bool {
        self.leave.load(Ordering::Relaxed)
    }

    fn dismiss(&self) {
        self.leave.store(true, Ordering::Relaxed);
        self.told_to_leave.notify_one();
    }

    /// Waits until the worker is to end.
    pub async fn dismissed(&self) {
        while !self.is_leaving() {
            self.told_to_leave.notified().await;
        }
    }

    pub fn set(&self, activity: Activity) {
        self.activity.store(activity as u8, Ordering::Relaxed);
    }

    fn is(&self, activity: Activity) -> bool {
        self.activity.load(Ordering::Relaxed) == activity as u8
    }

    /// The server has agreed to send a part.
    pub fn answered(&self, address: Option<IpAddr>) {
        *self.address.lock().unwrap() = address;
        if self.is_probe {
            self.is_accepted.store(true, Ordering::Relaxed);
        }
    }

    pub fn count(&self, bytes: usize) {
        self.received.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn speed(&self) -> Option<f64> {
        Some(self.speed.load(Ordering::Relaxed) as f64).filter(|speed| *speed > 0.0)
    }
}

/// How a lane has done so far, as the supervisor sees it.
struct Tracked {
    lane: Arc<Lane>,
    bytes: u64,
    measured: Instant,
    was_receiving: bool,
    receiving_for: Duration,
    speed: f64,
}

/// Whether a source may be used.
#[derive(Debug, Clone, PartialEq)]
enum Standing {
    Ready,
    /// Nobody has looked at it so far.
    Untested,
    Testing,
    /// Not used, perhaps for a reason that is not its fault.
    Unused(Option<String>),
    Slow(Instant),
    Failed {
        until: Option<Instant>,
        note: String,
    },
}

pub(crate) struct Member {
    pub source: Arc<Source>,
    pub role: SourceRole,
    /// By somebody else than the user, so [`ldm_types::Settings::use_mirrors`] decides.
    pub is_announced: bool,
    remote: Arc<Remote>,
    standing: Standing,
    quota: Quota,
    growth: Growth,
    lanes: Vec<Tracked>,
    /// Of lanes that have ended.
    received_before: u64,
    replace_after: Option<Instant>,
    replacements: u32,
    chances: u32,
    faults: Vec<Instant>,
}

impl Member {
    fn new(source: Arc<Source>, role: SourceRole, is_announced: bool, standing: Standing) -> Self {
        Self {
            source,
            role,
            is_announced,
            remote: Arc::default(),
            standing,
            quota: Quota::default(),
            growth: Growth::new(if role == SourceRole::Origin { ORIGIN_LANES } else { MIRROR_LANES }),
            lanes: Vec::new(),
            received_before: 0,
            replace_after: None,
            replacements: 0,
            chances: 0,
            faults: Vec::new(),
        }
    }

    fn staying(&self) -> impl Iterator<Item = &Tracked> {
        self.lanes.iter().filter(|tracked| !tracked.lane.is_leaving())
    }

    fn received(&self) -> u64 {
        let lanes = self.lanes.iter().map(|tracked| tracked.lane.received.load(Ordering::Relaxed));
        self.received_before + lanes.sum::<u64>()
    }

    pub fn speed(&self) -> f64 {
        self.lanes.iter().filter(|tracked| tracked.was_receiving).map(|tracked| tracked.speed).sum()
    }

    pub fn connections(&self) -> usize {
        self.lanes.iter().filter(|tracked| tracked.lane.is(Activity::Receiving)).count()
    }

    pub fn state(&self) -> SourceState {
        match self.standing {
            Standing::Ready if self.connections() > 0 => SourceState::Active,
            Standing::Ready | Standing::Untested | Standing::Testing | Standing::Unused(_) => {
                SourceState::Idle
            }
            Standing::Slow(_) => SourceState::Slow,
            Standing::Failed { .. } => SourceState::Failed,
        }
    }

    /// Fit for the user.
    pub fn note(&self) -> Option<String> {
        match &self.standing {
            Standing::Ready => self.quota.trouble().map(|error| error.message.clone()),
            Standing::Untested => None,
            Standing::Testing => Some("Being tested".to_owned()),
            Standing::Unused(note) => note.clone(),
            Standing::Failed { note, .. } => Some(note.clone()),
            Standing::Slow(_) => Some("Much slower than the others".to_owned()),
        }
    }
}

/// What the supervisor knows about the download when it plans.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Situation {
    pub now: Instant,
    /// The most connections at the same time.
    pub allowed: usize,
    /// More connections would not help, because of a limit or because the end is near.
    pub is_steady: bool,
    /// Parts can be fetched in any order.
    pub is_divisible: bool,
    /// And from others than the origin.
    pub uses_mirrors: bool,
    /// [`ldm_types::Settings::use_mirrors`].
    pub uses_announced: bool,
}

/// The origin and its mirrors. The origin comes first and is never given up.
pub(crate) struct Sources {
    members: Vec<Member>,
    timing: Timing,
}

impl Sources {
    pub fn new(origin: Arc<Source>) -> Self {
        let timing = origin.timing.clone();
        let origin = Member::new(origin, SourceRole::Origin, false, Standing::Ready);
        Self { members: vec![origin], timing }
    }

    /// For torrents, whose client keeps its own.
    pub fn none() -> Self {
        Self { members: Vec::new(), timing: Timing::default() }
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// How many sources are sending.
    pub fn active(&self) -> usize {
        self.members.iter().filter(|member| member.connections() > 0).count()
    }

    /// Returns its index. It is not used before [`Self::admit`].
    pub fn add(&mut self, source: Arc<Source>, role: SourceRole, is_announced: bool) -> usize {
        self.members.push(Member::new(source, role, is_announced, Standing::Untested));
        self.members.len() - 1
    }

    /// The mirror has the file that `remote` describes in the words of that mirror.
    pub fn admit(&mut self, member: usize, remote: Remote) {
        self.members[member].remote = Arc::new(remote);
        self.members[member].standing = Standing::Ready;
    }

    pub fn leave_out(&mut self, member: usize, note: Option<String>) {
        self.members[member].standing = Standing::Unused(note);
    }

    pub fn is_left_out(&self, member: usize) -> bool {
        matches!(self.members[member].standing, Standing::Unused(_))
    }

    /// Mirrors that have turned out to be much slower than the others.
    pub fn slow_mirrors(&self) -> usize {
        self.members.iter().filter(|member| matches!(member.standing, Standing::Slow(_))).count()
    }

    /// For good.
    pub fn refuse(&mut self, member: usize, note: impl Into<String>) {
        self.members[member].retire(Standing::Failed { until: None, note: note.into() });
    }

    /// Mirrors that could send right away.
    pub fn ready_mirrors(&self) -> usize {
        let is_ready = |member: &&Member| member.standing == Standing::Ready;
        self.members.iter().skip(1).filter(is_ready).count()
    }

    pub fn test(&mut self, member: usize) {
        self.members[member].standing = Standing::Testing;
    }

    /// Whether more mirrors may become ready soon.
    pub fn is_testing(&self) -> bool {
        self.members.iter().any(|m| matches!(m.standing, Standing::Untested | Standing::Testing))
    }

    /// The origin has just answered with `remote`, or has `failed`. `is_single` if it must not get
    /// more than one request at a time.
    pub fn begin(&mut self, remote: &Remote, failed: Option<TransportError>, is_single: bool) {
        let origin = &mut self.members[0];
        origin.remote = Arc::new(remote.clone());
        origin.quota = if is_single { Quota::new(1, false) } else { Quota::default() };
        if let Some(error) = failed {
            origin.quota.failed(Instant::now(), 0, error, false, false, |count| self.timing.backoff(count));
        }
    }

    pub fn open_lane(&mut self, member: usize) -> Arc<Lane> {
        let owner = &mut self.members[member];
        let is_probe = owner.quota.is_probing();
        let lane = Arc::new(Lane::new(member, owner.source.clone(), owner.remote.clone(), is_probe));
        owner.lanes.push(Tracked {
            lane: lane.clone(),
            bytes: 0,
            measured: Instant::now(),
            was_receiving: false,
            receiving_for: Duration::ZERO,
            speed: 0.0,
        });
        owner.growth.disturbed();
        lane
    }

    pub fn close_lane(&mut self, lane: &Arc<Lane>) {
        let owner = &mut self.members[lane.member];
        owner.lanes.retain(|tracked| !Arc::ptr_eq(&tracked.lane, lane));
        owner.received_before += lane.received.load(Ordering::Relaxed);
        owner.growth.disturbed();
    }

    /// Decides which connections to open, and tells others to end.
    pub fn plan(&mut self, situation: Situation) -> Vec<Arc<Lane>> {
        let Situation { now, allowed, .. } = situation;
        for member in &mut self.members {
            member.refresh(now, allowed, self.timing.backoff(1));
        }
        let shares = self.shares(situation);
        if situation.is_divisible {
            for (member, &share) in self.members.iter_mut().zip(&shares) {
                member.shrink_to(share);
            }
        }
        let mut lanes = self.members.iter().flat_map(|member| &member.lanes);
        // Whoever has nothing to do takes over what becomes free.
        if lanes.any(|tracked| tracked.lane.is(Activity::Idle) && !tracked.lane.is_leaving()) {
            return Vec::new();
        }
        let mut open: usize = self.members.iter().map(|member| member.lanes.len()).sum();
        let mut new = Vec::new();
        for (index, share) in shares.into_iter().enumerate() {
            let missing = share.saturating_sub(self.members[index].staying().count());
            if self.members[index].quota.is_open() {
                let count = missing.min(allowed.saturating_sub(open));
                open += count;
                new.extend((0..count).map(|_| self.open_lane(index)));
            }
        }
        new
    }

    /// When a plan could look different although nothing has happened.
    pub fn wakes_at(&self) -> Option<Instant> {
        let of = |member: &Member| match &member.standing {
            Standing::Ready => member.quota.wakes_at(),
            Standing::Untested | Standing::Testing | Standing::Unused(_) => None,
            Standing::Slow(until) => Some(*until),
            Standing::Failed { until, .. } => *until,
        };
        self.members.iter().filter_map(of).min()
    }

    /// A mirror will be tried again in a moment, so nothing is lost yet.
    pub fn is_hopeful(&self) -> bool {
        let is_pausing =
            |member: &Member| member.standing == Standing::Ready && member.quota.wakes_at().is_some();
        self.members.iter().skip(1).any(is_pausing)
    }

    /// Why the origin sends nothing.
    pub fn trouble(&self) -> Option<TransportError> {
        self.members[0].quota.last_trouble().cloned()
    }

    fn is_usable(&self, index: usize, situation: Situation) -> bool {
        let member = &self.members[index];
        let is_permitted = !member.is_announced || situation.uses_announced;
        index == 0 || situation.uses_mirrors && is_permitted && member.standing == Standing::Ready
    }

    /// How many connections each source should have. Everybody gets a chance to show what it can do;
    /// after that they go where they bring most.
    fn shares(&self, situation: Situation) -> Vec<usize> {
        let count = self.members.len();
        let staying: Vec<usize> = self.members.iter().map(|member| member.staying().count()).collect();
        let is_running = staying.iter().any(|&lanes| lanes > 0);
        // Nobody has to keep up with a source that is not there any more.
        let is_usable = |index: &usize| self.is_usable(*index, situation);
        let speed = |index: usize| self.members[index].growth.speed_per_lane();
        let speeds: Vec<Option<f64>> =
            (0..count).map(|index| Some(index).filter(is_usable).and_then(speed)).collect();
        let best = speeds.iter().flatten().copied().fold(0.0, f64::max);
        let is_slow = |index: usize| speeds[index].is_some_and(|speed| speed < best * TOO_SLOW);
        let capacity = |index: usize| {
            let member = &self.members[index];
            if !is_usable(&index) || situation.is_steady && is_running && staying[index] == 0 {
                return 0;
            }
            // Mirrors like that are given up, but the origin stays at hand.
            let most = member.quota.limit().min(if is_slow(index) { 1 } else { member.growth.level() });
            if member.quota.is_open() { most } else { most.min(staying[index]) }
        };
        let capacities: Vec<usize> = (0..count).map(capacity).collect();

        let mut order: Vec<usize> = (0..count).filter(|&index| capacities[index] > 0).collect();
        order.sort_by(|&a, &b| {
            let rank = |index: usize| match speeds[index] {
                _ if index == 0 && !is_slow(0) => f64::INFINITY,
                Some(speed) => speed,
                None => f64::MAX,
            };
            rank(b).total_cmp(&rank(a))
        });
        let mut shares = vec![0; count];
        let mut left = situation.allowed;
        for index in order.iter().copied().take(left) {
            shares[index] = 1;
            left -= 1;
        }
        while left > 0 {
            let value = |index: usize| {
                let speed = speeds[index].unwrap_or(best.max(1.0));
                if shares[index] < staying[index] { speed * WORTH_MOVING } else { speed }
            };
            let open = order.iter().copied().filter(|&index| shares[index] < capacities[index]);
            // The first of equals.
            let Some(next) = open.reduce(|a, b| if value(b) > value(a) { b } else { a }) else { break };
            shares[next] += 1;
            left -= 1;
        }
        shares
    }

    /// Call regularly. Replaces slow connections and gives up slow mirrors.
    pub fn measure(&mut self, situation: Situation) {
        let Situation { now, allowed, is_steady, .. } = situation;
        for member in &mut self.members {
            member.measure();
            if is_steady {
                member.growth.disturbed();
                continue;
            }
            member.rate_addresses();
            member.replace_laggard(now);
            let lanes = member.staying().count();
            let is_complete = member.lanes.iter().all(|tracked| tracked.receiving_for > Duration::ZERO);
            member.growth.observe(now, lanes, is_complete, member.received(), allowed);
        }
        let speed =
            |member: &Member| member.growth.speed_per_lane().filter(|_| member.standing == Standing::Ready);
        let best = self.members.iter().filter_map(speed).fold(0.0, f64::max);
        for member in self.members.iter_mut().skip(1) {
            let had_time = member.lanes.iter().any(|tracked| tracked.receiving_for >= LAGGING_AFTER);
            if had_time && speed(member).is_some_and(|speed| speed < best * TOO_SLOW) {
                let until = now + member.next_chance();
                member.retire(Standing::Slow(until));
            }
        }
    }

    /// A connection to the origin, or to a mirror that is not to blame for more than that, is gone.
    pub fn failed(&mut self, index: usize, error: TransportError, crowded: bool, progressed: bool) {
        let now = Instant::now();
        let timing = self.timing.clone();
        let member = &mut self.members[index];
        let others = member.staying().count();
        if index > 0 {
            member.faults.retain(|&fault| now - fault < FAULT_MEMORY);
            // A server that only refuses more connections is still of use.
            if !crowded || others == 0 {
                member.faults.push(now);
            }
            if member.faults.len() >= MIRROR_FAULTS || !error.transient && others == 0 {
                let until = error.transient.then(|| now + member.next_chance());
                member.retire(Standing::Failed { until, note: error.message });
                return;
            }
        }
        member.quota.failed(now, others, error, crowded, progressed, |count| timing.backoff(count));
    }

    /// The origin only sends the file as a whole, so one connection has to do.
    pub fn collapse(&mut self) {
        self.members[0].quota = Quota::new(1, false);
    }
}

impl Member {
    fn refresh(&mut self, now: Instant, allowed: usize, backoff: Duration) {
        let is_over = match &self.standing {
            Standing::Slow(until) => *until <= now,
            Standing::Failed { until, .. } => until.is_some_and(|until| until <= now),
            _ => false,
        };
        if is_over {
            self.standing = Standing::Ready;
            self.quota = Quota::default();
            self.growth = Growth::new(MIRROR_LANES);
        }
        self.quota.refresh(now, allowed);
        if self.lanes.iter().any(|tracked| tracked.lane.is_accepted.swap(false, Ordering::Relaxed)) {
            self.quota.accepted(now, allowed, backoff);
        }
    }

    fn next_chance(&mut self) -> Duration {
        self.chances += 1;
        SECOND_CHANCE.saturating_mul(1 << (self.chances - 1).min(6))
    }

    fn retire(&mut self, standing: Standing) {
        self.standing = standing;
        self.faults.clear();
        self.shrink_to(0);
    }

    fn shrink_to(&mut self, share: usize) {
        while self.staying().count() > share {
            let slowest = self.staying().min_by(|a, b| a.speed.total_cmp(&b.speed));
            let Some(slowest) = slowest else { return };
            slowest.lane.dismiss();
        }
    }

    fn measure(&mut self) {
        let now = Instant::now();
        for tracked in &mut self.lanes {
            let bytes = tracked.lane.received.load(Ordering::Relaxed);
            let new = bytes - std::mem::replace(&mut tracked.bytes, bytes);
            let time = now - std::mem::replace(&mut tracked.measured, now);
            let is_receiving = tracked.lane.is(Activity::Receiving);
            if is_receiving && tracked.was_receiving && !time.is_zero() {
                let speed = new as f64 / time.as_secs_f64();
                let is_first = tracked.receiving_for.is_zero();
                tracked.speed = if is_first { speed } else { tracked.speed * 0.7 + speed * 0.3 };
                tracked.receiving_for += time;
            } else if !is_receiving {
                tracked.receiving_for = Duration::ZERO;
            }
            tracked.was_receiving = is_receiving;
            tracked.lane.speed.store(tracked.speed as u64, Ordering::Relaxed);
        }
    }

    fn rate_addresses(&self) {
        let mut addresses = self.source.addresses();
        for tracked in self.staying().filter(|tracked| tracked.receiving_for >= RATED_AFTER) {
            if let Some(address) = *tracked.lane.address.lock().unwrap() {
                addresses.measured(address, tracked.speed);
            }
        }
    }

    /// Ends the slowest connection if others show that the server can do much better. The next one
    /// goes to a better address, if there is one.
    fn replace_laggard(&mut self, now: Instant) {
        if self.replace_after.is_some_and(|until| now < until) {
            return;
        }
        let rated = || self.staying().filter(|tracked| tracked.receiving_for >= RATED_AFTER);
        let Some(slowest) = rated()
            .filter(|tracked| tracked.receiving_for >= LAGGING_AFTER)
            .min_by(|a, b| a.speed.total_cmp(&b.speed))
        else {
            return;
        };
        let mut others: Vec<f64> = rated()
            .filter(|tracked| !Arc::ptr_eq(&tracked.lane, &slowest.lane))
            .map(|tracked| tracked.speed)
            .collect();
        others.sort_by(|a, b| b.total_cmp(a));
        // One of the best, but not a single lucky one among many.
        if others.get(others.len() / 4).is_none_or(|&usual| slowest.speed >= usual * LAGGING) {
            return;
        }
        if let Some(address) = *slowest.lane.address.lock().unwrap() {
            self.source.addresses().is_slow(address);
        }
        slowest.lane.dismiss();
        self.replace_after = Some(now + REPLACE_PAUSE.saturating_mul(1 << self.replacements.min(5)));
        self.replacements += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tokio::time::advance;

    use super::*;
    use crate::source::{permanent, transient};
    use crate::transport::{BoxFuture, Request, Response, Transport};

    struct Nobody;

    impl Transport for Nobody {
        fn get<'a>(&'a self, _: Request) -> BoxFuture<'a, Result<Response, TransportError>> {
            Box::pin(async { Err(transient("nobody is there")) })
        }
    }

    fn source() -> Arc<Source> {
        Arc::new(Source::new(Arc::new(Nobody), String::new(), Vec::new(), Timing::default()))
    }

    fn with_mirrors(count: usize) -> Sources {
        let mut sources = Sources::new(source());
        for _ in 0..count {
            let index = sources.add(source(), SourceRole::Mirror, false);
            sources.admit(index, Remote::default());
        }
        sources
    }

    fn situation(allowed: usize) -> Situation {
        Situation {
            now: Instant::now(),
            allowed,
            is_steady: false,
            is_divisible: true,
            uses_mirrors: true,
            uses_announced: true,
        }
    }

    /// Servers whose speed depends on the number of connections. Returns how many each has in the end.
    async fn simulate(
        sources: &mut Sources,
        speeds: &[&dyn Fn(usize) -> f64],
        allowed: usize,
        seconds: f64,
    ) -> Vec<usize> {
        let mut lanes: Vec<Arc<Lane>> = Vec::new();
        for _ in 0..(seconds * 10.0) as usize {
            advance(Duration::from_millis(100)).await;
            for gone in lanes.extract_if(.., |lane| lane.is_leaving()) {
                sources.close_lane(&gone);
            }
            let mut counts = HashMap::new();
            lanes.iter().for_each(|lane| *counts.entry(lane.member).or_insert(0) += 1);
            for lane in &lanes {
                let count = counts[&lane.member];
                lane.count((speeds[lane.member](count) / count as f64 / 10.0) as usize);
                lane.set(Activity::Receiving);
            }
            sources.measure(situation(allowed));
            lanes.extend(sources.plan(situation(allowed)));
            assert!(lanes.len() <= allowed, "{} connections", lanes.len());
        }
        (0..speeds.len()).map(|index| lanes.iter().filter(|lane| lane.member == index).count()).collect()
    }

    const MB: f64 = 1e6;

    #[tokio::test(start_paused = true)]
    async fn connections_go_where_they_bring_most() {
        let each = |speed: f64| move |lanes: usize| speed * lanes as f64;
        let all = |speed: f64| move |_: usize| speed;
        // The servers limit each connection, and the mirror is three times as fast.
        let lanes = simulate(&mut with_mirrors(1), &[&each(MB), &each(3.0 * MB)], 8, 20.0).await;
        assert_eq!(lanes, [1, 7]);
        // About the same speed: moving would only cost time.
        let lanes = simulate(&mut with_mirrors(1), &[&each(MB), &each(1.1 * MB)], 8, 20.0).await;
        assert!(lanes[0] >= 4 && lanes[1] >= 1, "{lanes:?}");
        // They limit the client, so a few connections to each are best.
        let speeds: [&dyn Fn(usize) -> f64; 3] = [&all(3.5 * MB), &all(1.8 * MB), &all(1.8 * MB)];
        let lanes = simulate(&mut with_mirrors(2), &speeds, 8, 20.0).await;
        assert!(lanes.iter().all(|&lanes| (1..=4).contains(&lanes)), "{lanes:?}");
        // One connection cannot be divided.
        assert_eq!(simulate(&mut with_mirrors(2), &speeds, 1, 5.0).await, [1, 0, 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn slow_servers_get_out_of_the_way() {
        let each = |speed: f64| move |lanes: usize| speed * lanes as f64;
        let mut sources = with_mirrors(1);
        assert_eq!(simulate(&mut sources, &[&each(MB), &each(0.02 * MB)], 8, 10.0).await, [8, 0]);
        assert_eq!(sources.members()[1].state(), SourceState::Slow);
        // The origin is kept, but does not cost more than one place.
        let mut sources = with_mirrors(1);
        assert_eq!(simulate(&mut sources, &[&each(0.02 * MB), &each(MB)], 8, 20.0).await, [1, 7]);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_is_compared_with_a_mirror_that_is_gone() {
        let each = |speed: f64| move |lanes: usize| speed * lanes as f64;
        let mut sources = with_mirrors(1);
        let speeds: [&dyn Fn(usize) -> f64; 2] = [&each(0.05 * MB), &each(3.0 * MB)];
        assert_eq!(simulate(&mut sources, &speeds, 8, 20.0).await, [1, 7]);
        let lanes = sources.members[1].lanes.iter().map(|tracked| tracked.lane.clone());
        lanes.collect::<Vec<_>>().iter().for_each(|lane| sources.close_lane(lane));
        let lanes = sources.members[0].lanes.iter().map(|tracked| tracked.lane.clone());
        lanes.collect::<Vec<_>>().iter().for_each(|lane| sources.close_lane(lane));
        sources.refuse(1, "gone");
        assert_eq!(simulate(&mut sources, &speeds, 8, 20.0).await, [8, 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn mirrors_have_few_chances_and_the_origin_many() {
        let mut sources = with_mirrors(1);
        for index in [0, 1] {
            for _ in 0..MIRROR_FAULTS {
                sources.failed(index, transient("it broke"), false, false);
            }
        }
        assert_eq!(sources.members()[0].state(), SourceState::Idle);
        assert_eq!(sources.members()[1].state(), SourceState::Failed);
        assert_eq!(sources.members()[1].note().as_deref(), Some("it broke"));
        assert!(!sources.is_hopeful() && sources.ready_mirrors() == 0);
        advance(SECOND_CHANCE).await;
        for lane in sources.plan(situation(8)) {
            sources.close_lane(&lane);
        }
        assert_eq!(sources.ready_mirrors(), 1);
        sources.failed(1, permanent("it is gone"), false, false);
        advance(SECOND_CHANCE * 100).await;
        sources.plan(situation(8));
        assert_eq!(sources.ready_mirrors(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_mirror_that_only_limits_connections_stays() {
        let mut sources = with_mirrors(1);
        let _lanes = sources.plan(situation(8));
        assert_eq!(sources.members()[1].lanes.len(), 2);
        for _ in 0..2 * MIRROR_FAULTS {
            sources.failed(1, transient("too many connections"), true, false);
        }
        assert_eq!(sources.ready_mirrors(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_new_begins_when_the_end_is_near() {
        let mut sources = with_mirrors(1);
        let steady = Situation { is_steady: true, uses_mirrors: false, ..situation(8) };
        assert_eq!(sources.plan(steady).len(), 4, "the first ones are needed in any case");
        assert!(sources.plan(Situation { is_steady: true, ..situation(8) }).is_empty());
        assert_eq!(sources.plan(situation(8)).len(), 2);
    }
}
