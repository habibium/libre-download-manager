use std::io;
use std::sync::{Arc, Mutex, Weak};

use ldm_engine::{
    BoxFuture, MagnetFacts, Resolved, RunningTorrent, TorrentClient, TorrentFacts, TorrentInsight,
    TorrentJob, TorrentNetwork, TorrentNumbers, TorrentOutcome, TorrentPlace,
};

use crate::metainfo::{Magnet, Metainfo};
use crate::network::Network;
use crate::storage::Storage;
use crate::swarm::{self, Running};
use crate::{Options, resolve};

/// One per engine. Costs nothing while no torrent runs.
#[derive(Debug, Default)]
pub struct Client {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    options: Arc<Options>,
    network: Mutex<Weak<Network>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.options.fmt(f)
    }
}

impl Client {
    pub fn new(options: Options) -> Self {
        Self { shared: Arc::new(Shared { options: Arc::new(options), network: Mutex::default() }) }
    }
}

impl Shared {
    /// The one that others use already, if there is one.
    fn network(&self, environment: TorrentNetwork) -> Arc<Network> {
        let mut current = self.network.lock().unwrap();
        current.upgrade().unwrap_or_else(|| {
            let network = Network::start(self.options.clone(), environment);
            *current = Arc::downgrade(&network);
            network
        })
    }
}

impl TorrentClient for Client {
    fn read(&self, content: &[u8]) -> Result<TorrentFacts, String> {
        Metainfo::parse(content).map(|meta| meta.facts())
    }

    fn read_magnet(&self, link: &str) -> Result<MagnetFacts, String> {
        Magnet::parse(link).map(Magnet::facts)
    }

    fn resolve(&self, link: &str, network: TorrentNetwork) -> BoxFuture<'static, Resolved> {
        let (magnet, shared) = (Magnet::parse(link), self.shared.clone());
        Box::pin(async move {
            match magnet {
                Ok(magnet) => resolve::resolve(shared.network(network), magnet).await,
                // The engine has read it before.
                Err(_) => std::future::pending().await,
            }
        })
    }

    fn start(&self, job: TorrentJob) -> (Arc<dyn RunningTorrent>, BoxFuture<'static, TorrentOutcome>) {
        let meta = match Metainfo::parse(&job.place.content) {
            Ok(meta) => Arc::new(meta),
            Err(error) => return (Arc::new(Broken), Box::pin(async move { TorrentOutcome::Failed(error) })),
        };
        let running = Running::new(meta.clone(), &job);
        let (shared, handle) = (self.shared.clone(), running.clone());
        let run = async move {
            let network = shared.network(job.network.clone());
            swarm::run(meta, running, network, job).await
        };
        (handle, Box::pin(run))
    }

    fn describe(&self, place: &TorrentPlace) -> TorrentInsight {
        Metainfo::parse(&place.content).map(|meta| Storage::describe(&meta, place).0).unwrap_or_default()
    }

    fn delete(&self, place: &TorrentPlace, finished: bool) -> io::Result<()> {
        match Metainfo::parse(&place.content) {
            Ok(meta) => Storage::delete(Arc::new(meta), place, finished),
            Err(_) => Ok(()),
        }
    }
}

struct Broken;

impl RunningTorrent for Broken {
    fn numbers(&self) -> TorrentNumbers {
        TorrentNumbers::default()
    }

    fn insight(&self) -> TorrentInsight {
        TorrentInsight::default()
    }

    fn select(&self, _: Vec<u32>) {}

    fn limit_sources(&self, _: u32) {}
}
