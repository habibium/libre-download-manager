//! The engine for phones, where it runs inside the app.
//!
//! Kotlin and Swift cannot use the engine's own types, so this mirrors them.

#[cfg(target_os = "android")]
mod android;
mod remote;
mod types;

use std::path::PathBuf;
use std::sync::Arc;

use ldm_engine::types::{
    Cookie, DownloadDetails, Link, Login, MediaPreview, PageLinks, Priority, QueueMove, SettingsPatch, Stats,
    TorrentPreview,
};
use ldm_engine::{Engine as Inner, EngineConfig};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::broadcast::error::RecvError;

pub use types::{
    AddRequest, Config, Download, DownloadState, EngineError, EngineEvent, EngineStatus, FetchedPiece,
    HandOver, Header, MediaPrograms, MediaTool, MediaTools, Piece, Settings, SettingsChange,
};

uniffi::setup_scaffolding!();

type Result<T, E = EngineError> = std::result::Result<T, E>;

#[uniffi::export(with_foreign)]
pub trait EngineListener: Send + Sync {
    /// Called from a thread of the engine, in the right order. Must return
    /// quickly and must not call the engine. The first event is a snapshot.
    fn on_event(&self, event: EngineEvent);
}

/// Open only one at a time per state folder.
#[derive(uniffi::Object)]
pub struct Engine {
    inner: Inner,
    runtime: Option<Runtime>,
}

#[uniffi::export]
impl Engine {
    /// Loads the saved state and continues what was running. Blocks for a
    /// moment, so do not call it on the main thread.
    #[uniffi::constructor]
    pub fn open(config: Config, listener: Arc<dyn EngineListener>) -> Result<Arc<Self>> {
        let mut runtime = Builder::new_multi_thread();
        runtime.worker_threads(2).max_blocking_threads(16).thread_name("ldm-engine").enable_all();
        #[cfg(target_os = "android")]
        runtime.on_thread_start(android::attach_thread);
        let runtime = runtime.build().map_err(ldm_engine::Error::from)?;
        let mut engine_config = EngineConfig::new(config.state_dir, config.default_download_dir);
        engine_config.home = config.home.map(PathBuf::from);
        engine_config.held = config.held;
        #[cfg(feature = "torrents")]
        {
            engine_config.torrents = Some(Arc::new(ldm_torrent::Client::default()));
        }
        #[cfg(all(feature = "videos", not(target_os = "ios")))]
        if let Some(programs) = config.media.filter(|programs| !programs.yt_dlp.is_empty()) {
            let options = ldm_media::Options { bundled: Some(programs.into()), ..Default::default() };
            engine_config.media = Some(Arc::new(ldm_media::Client::new(options)));
        }
        let inner = runtime.block_on(Inner::open(engine_config))?;
        runtime.spawn(forward_events(inner.clone(), listener));
        Ok(Arc::new(Self { inner, runtime: Some(runtime) }))
    }

    pub async fn add(&self, request: AddRequest) -> Result<Download> {
        Ok(self.inner.add(request.into()).await?.into())
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<Download> {
        self.inner.list().into_iter().map(Into::into).collect()
    }

    pub fn get(&self, id: u64) -> Result<Download> {
        Ok(self.inner.get(id)?.into())
    }

    /// Lists the files of a torrent before it is added: `url` is a magnet link or the address of a
    /// `.torrent` file, or `torrent` its content in Base64. For a magnet link this asks other users
    /// and takes up to two minutes; cancelling the call ends that.
    pub async fn inspect_torrent(
        &self,
        url: Option<String>,
        torrent: Option<String>,
    ) -> Result<TorrentPreview> {
        Ok(self.inner.inspect_torrent(url, torrent).await?)
    }

    /// Changes which files of a torrent are fetched, by index.
    pub async fn select_files(&self, id: u64, files: Vec<u32>) -> Result<Download> {
        Ok(self.inner.select_files(id, files).await?.into())
    }

    pub async fn pause(&self, id: u64) -> Result<Download> {
        Ok(self.inner.pause(id).await?.into())
    }

    /// Continues a paused, retries a failed, restarts a cancelled download.
    pub async fn resume(&self, id: u64) -> Result<Download> {
        Ok(self.inner.resume(id).await?.into())
    }

    /// Deletes the partial data but keeps the entry.
    pub async fn cancel(&self, id: u64) -> Result<Download> {
        Ok(self.inner.cancel(id).await?.into())
    }

    /// Partial data is always deleted, a finished file only with `delete_file`.
    pub async fn remove(&self, id: u64, delete_file: bool) -> Result<()> {
        Ok(self.inner.remove(id, delete_file).await?)
    }

    /// Bytes per second; `0` means unlimited.
    pub async fn set_speed_limit(&self, id: u64, bytes_per_second: u64) -> Result<Download> {
        Ok(self.inner.set_speed_limit(id, bytes_per_second).await?.into())
    }

    pub async fn set_priority(&self, id: u64, priority: Priority) -> Result<Download> {
        Ok(self.inner.set_priority(id, priority).await?.into())
    }

    /// Changes the place among the queued downloads of the same priority.
    pub async fn move_in_queue(&self, id: u64, to: QueueMove) -> Result<Download> {
        Ok(self.inner.move_in_queue(id, to).await?.into())
    }

    /// Unix seconds, or as soon as possible without.
    pub async fn set_start_at(&self, id: u64, start_at: Option<u64>) -> Result<Download> {
        Ok(self.inner.set_start_at(id, start_at).await?.into())
    }

    /// Renames or moves the file, finished or not. What is missing stays as it is.
    pub async fn relocate(
        &self,
        id: u64,
        filename: Option<String>,
        directory: Option<String>,
    ) -> Result<Download> {
        Ok(self.inner.relocate(id, filename, directory.map(Into::into)).await?.into())
    }

    /// Goes on from a new address, if it leads to the same file.
    pub async fn renew(&self, id: u64, request: AddRequest) -> Result<Download> {
        Ok(self.inner.renew(id, request.into()).await?.into())
    }

    /// Unpacks a finished archive into a folder next to it.
    pub async fn unpack(&self, id: u64) -> Result<Download> {
        Ok(self.inner.unpack(id).await?.into())
    }

    /// Finds the links in a text, and makes many of one with a pattern such as `[001-120]`.
    /// Nothing if that would be too much, see `links.read` in `docs/protocol.md`.
    pub fn read_links(&self, text: String) -> Vec<Link> {
        self.inner.read_links(&text).unwrap_or_default()
    }

    /// Everything that a web page leads to.
    pub async fn page_links(&self, url: String, cookies: Vec<Cookie>) -> Result<PageLinks> {
        Ok(self.inner.page_links(&url, cookies).await?)
    }

    /// What is there for a video on a page. Takes several seconds.
    pub async fn inspect_media(&self, url: String, cookies: Vec<Cookie>) -> Result<MediaPreview> {
        Ok(self.inner.inspect_media(&url, cookies).await?)
    }

    /// Which programs for videos there are. Asks them for their version the first time, which takes a
    /// moment. `is_supported` is false without `Config::media`.
    pub async fn media_tools(&self) -> MediaTools {
        self.inner.media_tools().await.into()
    }

    /// Fetches a newer yt-dlp in the background, if the app has named a folder for that. Ask
    /// `media_tools` once a second for the progress.
    pub async fn install_media_tools(&self) -> Result<MediaTools> {
        Ok(self.inner.install_media_tools().await?.into())
    }

    /// Goes back to the yt-dlp that came with the app.
    pub async fn remove_media_tools(&self) -> Result<MediaTools> {
        Ok(self.inner.remove_media_tools().await?.into())
    }

    /// For Android, which tells only apps about the proxy of a network. Holds where the settings say
    /// `ProxyMode::System`, for all engines of the process. `None` if there is none.
    pub fn set_system_proxy(&self, address: Option<String>, bypass: Vec<String>) {
        ldm_engine::set_system_proxy(address.as_deref(), bypass);
    }

    /// Names and passwords for sites that ask for them. The passwords never come back.
    pub fn logins(&self) -> Vec<Login> {
        self.inner.logins()
    }

    pub async fn set_login(&self, host: String, username: String, password: String) -> Result<Vec<Login>> {
        Ok(self.inner.set_login(&host, username, password).await?)
    }

    pub async fn remove_login(&self, host: String) -> Result<Vec<Login>> {
        Ok(self.inner.remove_login(&host).await?)
    }

    pub fn status(&self) -> EngineStatus {
        self.inner.status().into()
    }

    /// For a view of one download. Ask about once a second while it is shown.
    pub fn details(&self, id: u64) -> Result<DownloadDetails> {
        Ok(self.inner.details(id)?)
    }

    /// All downloads together. Ask about once a second while they are shown.
    pub async fn stats(&self) -> Stats {
        self.inner.stats().await
    }

    pub async fn pause_all(&self) -> Result<()> {
        Ok(self.inner.pause_all().await?)
    }

    pub async fn resume_all(&self) -> Result<()> {
        Ok(self.inner.resume_all().await?)
    }

    /// Drops completed, failed and cancelled entries; finished files stay.
    pub async fn clear_finished(&self) -> Result<()> {
        Ok(self.inner.clear_finished().await?)
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings().into()
    }

    pub async fn update_settings(&self, change: SettingsChange) -> Result<Settings> {
        Ok(self.inner.update_settings(SettingsPatch::from(change)).await?.into())
    }

    /// Whether anything is running or queued.
    pub fn is_busy(&self) -> bool {
        self.inner.is_busy()
    }

    /// For a device that loses its network, or has only one that must not be
    /// used: all downloads wait in the queue until `release`. They keep their
    /// progress and do not use up their retries.
    pub async fn hold(&self) {
        self.inner.hold().await;
    }

    pub fn release(&self) {
        self.inner.release();
    }

    /// For systems that suspend the app: stops the running downloads that the
    /// system can continue and tells what they lack. They keep the state
    /// `Downloading`, even after a restart, until `end_hand_over`.
    ///
    /// Downloads without range support and those with credentials stay here.
    pub async fn hand_over(&self, piece_size: u64) -> Vec<HandOver> {
        self.inner.hand_over(piece_size).await.into_iter().map(Into::into).collect()
    }

    /// Checks a fetched piece and copies it into the download. An error leaves
    /// the download as it was; the engine then fetches the piece itself later.
    pub async fn take_back(&self, id: u64, piece: FetchedPiece) -> Result<Download> {
        Ok(self.inner.take_back(id, piece.into()).await?.into())
    }

    /// Continues everything that was handed over. Call this whenever the app
    /// runs again and no fetched pieces are left to take back.
    pub async fn end_hand_over(&self) {
        self.inner.end_hand_over().await;
    }

    /// Saves all progress. The next `open` continues what was running.
    pub async fn shutdown(&self) {
        self.inner.shutdown().await;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Waiting is not allowed here, because this may be a thread of some other runtime.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

async fn forward_events(engine: Inner, listener: Arc<dyn EngineListener>) {
    loop {
        let (snapshot, mut events) = engine.subscribe();
        listener.on_event(snapshot.into());
        loop {
            match events.recv().await {
                Ok(event) => listener.on_event(event.into()),
                // The listener was too slow; a new snapshot makes up for it.
                Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return,
            }
        }
    }
}
