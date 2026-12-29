package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.AddRequest
import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.Connection
import io.github.habibium.libredownloadmanager.engine.Cookie
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadDetails
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineEvent
import io.github.habibium.libredownloadmanager.engine.EngineException
import io.github.habibium.libredownloadmanager.engine.EngineInterface
import io.github.habibium.libredownloadmanager.engine.EngineListener
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import io.github.habibium.libredownloadmanager.engine.FetchedPiece
import io.github.habibium.libredownloadmanager.engine.HandOver
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.Link
import io.github.habibium.libredownloadmanager.engine.LinkKind
import io.github.habibium.libredownloadmanager.engine.Login
import io.github.habibium.libredownloadmanager.engine.MediaDetails
import io.github.habibium.libredownloadmanager.engine.MediaEntry
import io.github.habibium.libredownloadmanager.engine.MediaFormat
import io.github.habibium.libredownloadmanager.engine.MediaPreview
import io.github.habibium.libredownloadmanager.engine.MediaQuality
import io.github.habibium.libredownloadmanager.engine.MediaSettings
import io.github.habibium.libredownloadmanager.engine.MediaTool
import io.github.habibium.libredownloadmanager.engine.MediaTools
import io.github.habibium.libredownloadmanager.engine.PageLinks
import io.github.habibium.libredownloadmanager.engine.Peer
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.ProxyMode
import io.github.habibium.libredownloadmanager.engine.ProxySettings
import io.github.habibium.libredownloadmanager.engine.QueueMove
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.SettingsChange
import io.github.habibium.libredownloadmanager.engine.Source
import io.github.habibium.libredownloadmanager.engine.SourceRole
import io.github.habibium.libredownloadmanager.engine.SourceState
import io.github.habibium.libredownloadmanager.engine.Stats
import io.github.habibium.libredownloadmanager.engine.Subtitle
import io.github.habibium.libredownloadmanager.engine.TimeWindow
import io.github.habibium.libredownloadmanager.engine.ToolOrigin
import io.github.habibium.libredownloadmanager.engine.TorrentDetails
import io.github.habibium.libredownloadmanager.engine.TorrentFile
import io.github.habibium.libredownloadmanager.engine.TorrentPreview
import io.github.habibium.libredownloadmanager.engine.Traffic
import kotlin.concurrent.thread
import kotlin.math.PI
import kotlin.math.sin
import kotlin.random.Random
import kotlinx.coroutines.delay

private const val KB = 1000L
private const val MB = 1000 * KB
private const val GB = 1000 * MB
private const val TB = 1000 * GB

/** Behaves like the engine without a network, for screenshots and tests of the screens. */
class DemoEngine(private val scene: String, private val listener: EngineListener) : EngineInterface {
    private val start = scene(scene)
    private val downloads = start.associateByTo(sortedMapOf()) { it.id }
    private val files = mutableMapOf<ULong, List<TorrentFile>>()
    private val random = Random(7)
    private var settings = Settings(
        downloadDir = Folders.downloads.path,
        connections = 8u,
        maxConcurrent = 3u,
        speedLimit = 0uL,
        maxRetries = 8u,
        useMirrors = true,
        githubProxies = listOf("https://gh-proxy.com", "https://ghfast.top"),
        uploadLimit = 0uL,
        seedRatio = 100u,
        torrentPort = 0u,
        torrentUpnp = false,
        extraTrackers = false,
        trackerLists = listOf("https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt"),
        proxy = ProxySettings(ProxyMode.SYSTEM, "", listOf(ProxyFields.LOCAL)),
        categories = demoCategories,
        sortIntoFolders = true,
        unpack = false,
        deleteUnpacked = false,
        downloadHours = TimeWindow(false, 127u, 60u, 420u),
        slowHours = TimeWindow(false, 31u, 540u, 1020u),
        slowNow = scene == "mixed",
        slowLimit = 20_000_000uL,
        media = MediaSettings(MediaFormat.BEST, null, emptyList(), true),
    )
    private var logins = listOf(Login("files.example.org", "anna"))
    private val began = System.currentTimeMillis() / 1000 - 200

    init {
        listener.onEvent(EngineEvent.Snapshot(downloads.values.toList(), settings, status()))
        thread(isDaemon = true, name = "demo") {
            while (true) {
                Thread.sleep(500)
                tick()
            }
        }
    }

    @Synchronized
    private fun tick() {
        for (download in downloads.values.toList()) {
            if (download.state != DownloadState.DOWNLOADING) continue
            val arrived = download.downloaded + download.speed / 2uL
            val total = download.total
            if (total != null && arrived >= total) {
                put(download.copy(downloaded = total, state = DownloadState.COMPLETED, verified = true, finishedAt = now()))
            } else {
                put(download.copy(downloaded = arrived))
            }
        }
    }

    private fun now() = (System.currentTimeMillis() / 1000).toULong()

    private fun put(download: Download): Download {
        val shown = download.described()
        downloads[shown.id] = shown
        listener.onEvent(EngineEvent.Updated(shown))
        return shown
    }

    @Synchronized
    private fun change(id: ULong, how: (Download) -> Download) = put(how(get(id)))

    override suspend fun add(request: AddRequest): Download = synchronized(this) {
        if (request.torrent == null && !Links.isLink(request.url)) throw EngineException.Invalid("this is not a valid URL")
        val known = downloads.values.find { it.url == request.url && it.url.isNotEmpty() }
        if (known != null && request.refuseKnown) throw EngineException.Known(known.id, "this download is in the list already")
        val isTorrent = request.torrent != null || Links.isTorrent(request.url)
        val name = request.filename ?: if (isTorrent) "Alpine Images 3.23" else request.url.substringAfterLast('/').ifEmpty { "download" }
        val added = demo(
            id = (downloads.keys.maxOrNull() ?: 0uL).toInt() + 1,
            name = name,
            state = if (request.startPaused) DownloadState.PAUSED else DownloadState.DOWNLOADING,
            total = 3 * GB,
            done = 0,
            speed = 5 * MB,
            kind = if (isTorrent) Kind.TORRENT else Kind.HTTP,
            priority = request.priority ?: Priority.NORMAL,
            url = request.url,
        )
        downloads[added.id] = added
        listener.onEvent(EngineEvent.Added(added))
        added
    }

    @Synchronized
    override fun get(id: ULong): Download = downloads[id] ?: throw EngineException.NotFound("there is no download $id")

    @Synchronized
    override fun list(): List<Download> = downloads.values.toList()

    override fun details(id: ULong): DownloadDetails {
        val info = get(id)
        val total = info.total?.asLong() ?: 0
        val share = if (total > 0) info.downloaded.toDouble() / total else 0.0
        val lanes = info.connections.toInt().coerceAtLeast(1)
        val connections = if (info.state != DownloadState.DOWNLOADING || info.kind == Kind.TORRENT) emptyList() else List(lanes) { lane ->
            val start = total / lanes * lane
            Connection(
                source = (lane % 2).toUInt(),
                start = start.toULong(),
                position = (start + total / lanes * share).toLong().toULong(),
                end = (start + total / lanes).toULong(),
                speed = info.speed / lanes.toUInt(),
            )
        }
        val map = if (total == 0L) ByteArray(0) else ByteArray(256) { cell ->
            if (info.kind == Kind.TORRENT) {
                return@ByteArray if (Random(cell).nextDouble() < share) 100 else 0
            }
            val inLane = cell / (256.0 / lanes) % 1.0
            ((share - inLane) * 256 / lanes * 100).toInt().coerceIn(0, 100).toByte()
        }
        val running = info.state == DownloadState.DOWNLOADING || info.state == DownloadState.SEEDING
        val history = if (running && info.speed > 0uL) wave(info.speed.toLong()) else emptyList()
        val sending = if (running && info.uploadSpeed > 0uL) wave(info.uploadSpeed.toLong()) else emptyList()
        return DownloadDetails(
            id = id,
            map = map,
            speedHistory = history,
            uploadHistory = sending,
            connections = connections,
            sources = if (info.kind == Kind.TORRENT || info.downloaded == 0uL) emptyList() else sources(info),
            averageSpeed = info.speed * 9uL / 10uL,
            peakSpeed = history.maxOrNull() ?: 0uL,
            activeSeconds = 234u,
            checksum = "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".takeIf { info.kind == Kind.HTTP },
            torrent = if (info.kind == Kind.TORRENT) torrent(info) else null,
            media = if (info.kind == Kind.MEDIA) MediaDetails("How the glass plates were restored", "Museum of Photography", "VideoExample", 635u, "1080p60 · VP9 · Opus") else null,
        )
    }

    private fun wave(speed: Long): List<ULong> {
        val now = System.currentTimeMillis() / 1000
        val count = (now - began).coerceIn(1, 300).toInt()
        return List(count) { index ->
            val second = now - count + index
            val noise = Random(second).nextDouble(-0.12, 0.12)
            (speed * (1 + 0.18 * sin(second * 2 * PI / 45) + noise)).toLong().toULong()
        }
    }

    private fun sources(info: Download) = listOf(
        source("releases.example.org", SourceRole.ORIGIN, SourceState.ACTIVE, 4, info.speed * 6uL / 10uL, info.downloaded * 60uL / 100uL),
        source("ftp.example.net", SourceRole.MIRROR, SourceState.ACTIVE, 4, info.speed * 4uL / 10uL, info.downloaded * 38uL / 100uL),
        source("mirror.example.edu", SourceRole.MIRROR, SourceState.SLOW, 0, 0u, info.downloaded * 2uL / 100uL, "20 times slower than the others"),
        source("gh-proxy.example.com", SourceRole.PROXY, SourceState.IDLE, 0, 0u, 0u),
        source("a-mirror-with-a-very-long-name.downloads.some-university.example", SourceRole.MIRROR, SourceState.FAILED, 0, 0u, 0u, "the server answered 404 Not Found"),
    )

    private fun source(host: String, role: SourceRole, state: SourceState, connections: Int, speed: ULong, done: ULong, note: String? = null) =
        Source(host, role, if (speed == 0uL && state == SourceState.ACTIVE) SourceState.IDLE else state, connections.toUInt(), speed, done, note)

    private fun torrent(info: Download): TorrentDetails {
        val share = info.downloaded.toDouble() / (info.total ?: 1uL).toDouble().coerceAtLeast(1.0)
        val listed = files.getOrPut(info.id) { torrentFiles() }
        return TorrentDetails(
            infoHash = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
            files = listed.map { it.copy(downloaded = (it.size.toDouble() * share).toULong()) },
            peers = List(37) { index ->
                Peer(
                    address = if (index % 5 == 0) "[2001:db8:85a3::8a2e:370:${7000 + index}]:51413" else "203.0.113.${index + 1}:51413",
                    client = listOf("qBittorrent 5.1", "Transmission 4.0.6", "Libre Download Manager 0.1", "")[index % 4],
                    speed = (MB / (index + 1)).toULong(),
                    uploadSpeed = if (index % 3 == 0) (120 * KB / (index + 1)).toULong() else 0u,
                    progress = ((index * 37) % 101) / 100.0,
                )
            },
            knownPeers = 214u,
            trackers = listOf("udp://tracker.example.org:1337/announce", "https://tracker.example.com/announce"),
            pieceLength = (4 shl 20).toUInt(),
            pieces = 742u,
            isPrivate = false,
        )
    }

    override suspend fun stats(): Stats {
        val all = list()
        val speed = all.sumOf { it.speed }
        val sending = all.sumOf { it.uploadSpeed }
        val thisHour = System.currentTimeMillis() / 1000 / 3600 * 3600
        val hours = if (all.isEmpty()) emptyList() else (0 until 31 * 24).reversed().mapNotNull { age ->
            val hour = thisHour - age * 3600
            val dice = Random(hour)
            if (dice.nextInt(9) != 0 || hour / 86400 % 7 == 3L) return@mapNotNull null
            Traffic(hour.toULong(), dice.nextLong(8 * GB).toULong(), dice.nextLong(GB).toULong(), dice.nextInt(1, 6).toUInt())
        }
        return Stats(
            speed = speed,
            uploadSpeed = sending,
            speedHistory = if (speed > 0uL) wave(speed.toLong()) else List(200) { 0uL },
            uploadHistory = if (sending > 0uL) wave(sending.toLong()) else List(200) { 0uL },
            hours = hours,
            totalDownloaded = if (all.isEmpty()) 0u else (1.2 * TB).toLong().toULong(),
            totalUploaded = if (all.isEmpty()) 0u else (310 * GB).toULong(),
            totalFiles = if (all.isEmpty()) 0u else 412u,
            freeSpace = Space.free().toULong(),
        )
    }

    override suspend fun pause(id: ULong) = change(id) {
        it.copy(state = if (it.state == DownloadState.SEEDING) DownloadState.COMPLETED else DownloadState.PAUSED, speed = 0u, uploadSpeed = 0u)
    }

    override suspend fun resume(id: ULong) = change(id) { it.copy(state = DownloadState.DOWNLOADING, speed = (3 * MB).toULong(), error = null, connections = 8u) }
    override suspend fun cancel(id: ULong) = change(id) { it.copy(state = DownloadState.CANCELLED, downloaded = 0u, speed = 0u) }
    override suspend fun setSpeedLimit(id: ULong, bytesPerSecond: ULong) = change(id) { it.copy(speedLimit = bytesPerSecond) }
    override suspend fun setPriority(id: ULong, priority: Priority) = change(id) { it.copy(priority = priority) }

    override suspend fun moveInQueue(id: ULong, to: QueueMove) = get(id)
    override suspend fun setStartAt(id: ULong, startAt: ULong?) = change(id) { it.copy(state = DownloadState.QUEUED, speed = 0u, startAt = startAt) }
    override suspend fun relocate(id: ULong, filename: String?, directory: String?) =
        change(id) { it.copy(filename = filename ?: it.filename, directory = directory ?: it.directory) }

    override suspend fun renew(id: ULong, request: AddRequest) = change(id) {
        it.copy(url = request.url, state = DownloadState.DOWNLOADING, speed = (3 * MB).toULong(), error = null, needsNewLink = false)
    }

    override suspend fun unpack(id: ULong) = change(id) { it.copy(unpacked = it.path.substringBeforeLast('.')) }

    override fun readLinks(text: String): List<Link> = Links.lines(text).flatMap { line ->
        val pattern = Regex("\\[(\\d+)-(\\d+)]").find(line)
        if (pattern == null) return@flatMap if (Links.isLink(line)) listOf(found(line)) else emptyList()
        val (from, to) = pattern.destructured
        (from.toInt()..to.toInt()).map { found(line.replace(pattern.value, it.toString().padStart(from.length, '0'))) }
    }

    private fun found(url: String, label: String = ""): Link {
        val name = url.substringAfterLast('/')
        val ending = name.substringAfterLast('.', "")
        val kind = when {
            Links.isTorrent(url) -> LinkKind.TORRENT
            "video.example" in url -> LinkKind.MEDIA
            ending.isEmpty() || ending == "html" -> LinkKind.PAGE
            else -> LinkKind.FILE
        }
        return Link(url, kind, name.takeIf { kind == LinkKind.FILE }, demoCategories.find { ending in it.extensions }?.id, label)
    }

    override suspend fun pageLinks(url: String, cookies: List<Cookie>): PageLinks {
        delay(1500)
        if ("empty" in url) return PageLinks("", emptyList())
        if ("404" in url) throw EngineException.Rejected("the server answered 404 Not Found")
        val place = "https://museum.example.org/scans"
        val pictures = (1..60).map { found("$place/plate-${it.toString().padStart(3, '0')}.jpg", "Plate $it") }
        val others = listOf(
            found("$place/catalogue.pdf", "The whole catalogue"),
            found("$place/everything.zip", "All plates in one archive"),
            found("https://video.example/watch/restoration", "How the plates were restored"),
            found("https://museum.example.org/about", "About the museum"),
            found("https://museum.example.org/contact", "Contact"),
        )
        return PageLinks("Scans of the glass plates, 1890 to 1920", others + pictures)
    }

    override suspend fun inspectMedia(url: String, cookies: List<Cookie>): MediaPreview {
        delay(2000)
        if ("video.example" !in url) throw EngineException.NoMedia("there is no video on this page")
        if ("private" in url) throw EngineException.NeedsLogin("the site shows this only to users who are logged in")
        val languages = listOf("en" to "English", "bn" to "Bangla", "de" to "German", "fr" to "French", "ar" to "Arabic")
        val entries = if ("list" !in url) emptyList() else (1..24).map {
            MediaEntry("https://video.example/watch/$it", "Lesson $it: What a compiler does with your code", (400 + it * 37).toULong())
        }
        return MediaPreview(
            url = url,
            title = if (entries.isEmpty()) "How the glass plates were restored" else "Compilers, summer 2026",
            author = "Museum of Photography",
            site = "VideoExample",
            duration = 635u,
            isLive = "live" in url,
            thumbnail = null,
            qualities = listOf(2160 to 1300 * MB, 1080 to 310 * MB, 720 to 140 * MB, 480 to 70 * MB)
                .map { (height, size) -> MediaQuality(height.toUInt(), if (height > 1000) 60u else 30u, height == 2160, size.toULong()) },
            audioSize = (10 * MB).toULong(),
            subtitles = languages.map { (code, name) -> Subtitle(code, name, isAutomatic = code != "en") },
            entries = entries,
        )
    }

    override suspend fun mediaTools(): MediaTools {
        val tools = listOf(
            MediaTool("yt-dlp", "Finds and fetches videos", true, ToolOrigin.BUNDLED, "2026.12.12", null),
            MediaTool("FFmpeg", "Joins picture and sound", false, ToolOrigin.BUNDLED, "", null),
            MediaTool("QuickJS", "Runs the scripts of YouTube", false, ToolOrigin.BUNDLED, "", null),
        )
        return MediaTools(true, true, tools, (3 * MB).toULong(), null, null)
    }

    override suspend fun installMediaTools() = mediaTools()
    override suspend fun removeMediaTools() = mediaTools()

    override fun setSystemProxy(address: String?, bypass: List<String>) = Unit
    override fun logins() = logins
    override suspend fun setLogin(host: String, username: String, password: String): List<Login> {
        logins = logins.filter { it.host != host } + Login(host, username)
        return logins
    }

    override suspend fun removeLogin(host: String): List<Login> {
        logins = logins.filter { it.host != host }
        return logins
    }

    /** The scene "waiting" is outside of the hours for downloads. */
    override fun status() = EngineStatus((now() + 7200uL).takeIf { scene == "waiting" }, settings.slowNow)

    override suspend fun remove(id: ULong, deleteFile: Boolean) = synchronized(this) {
        downloads.remove(id) ?: throw EngineException.NotFound("there is no download $id")
        listener.onEvent(EngineEvent.Removed(id))
    }

    override suspend fun pauseAll() = list().filter { it.canPause }.forEach { pause(it.id) }
    override suspend fun resumeAll() = list().filter { it.state == DownloadState.PAUSED }.forEach { resume(it.id) }
    override suspend fun clearFinished() = list().filter { it.state.isFinished }.forEach { remove(it.id, false) }
    override fun settings() = settings
    override suspend fun updateSettings(change: SettingsChange): Settings {
        settings = settings.copy(
            downloadDir = change.downloadDir ?: settings.downloadDir,
            connections = change.connections ?: settings.connections,
            maxConcurrent = change.maxConcurrent ?: settings.maxConcurrent,
            speedLimit = change.speedLimit ?: settings.speedLimit,
            maxRetries = change.maxRetries ?: settings.maxRetries,
            useMirrors = change.useMirrors ?: settings.useMirrors,
            githubProxies = change.githubProxies ?: settings.githubProxies,
            uploadLimit = change.uploadLimit ?: settings.uploadLimit,
            seedRatio = change.seedRatio ?: settings.seedRatio,
            torrentPort = change.torrentPort ?: settings.torrentPort,
            torrentUpnp = change.torrentUpnp ?: settings.torrentUpnp,
            extraTrackers = change.extraTrackers ?: settings.extraTrackers,
            trackerLists = change.trackerLists ?: settings.trackerLists,
            proxy = change.proxy ?: settings.proxy,
            categories = change.categories ?: settings.categories,
            sortIntoFolders = change.sortIntoFolders ?: settings.sortIntoFolders,
            unpack = change.unpack ?: settings.unpack,
            deleteUnpacked = change.deleteUnpacked ?: settings.deleteUnpacked,
            downloadHours = change.downloadHours ?: settings.downloadHours,
            slowHours = change.slowHours ?: settings.slowHours,
            slowNow = change.slowNow ?: settings.slowNow,
            slowLimit = change.slowLimit ?: settings.slowLimit,
            media = change.media ?: settings.media,
        )
        listener.onEvent(EngineEvent.SettingsChanged(settings))
        listener.onEvent(EngineEvent.StatusChanged(status()))
        return settings
    }

    override suspend fun inspectTorrent(url: String?, torrent: String?): TorrentPreview {
        if (url != null) delay(4000)
        val files = torrentFiles().map { it.copy(downloaded = 0u) }
        return TorrentPreview("Alpine Images 3.23", "c12fe1c06bba254a9dc9f519b335aa7c1367a88a", files.sumOf { it.size }, files)
    }

    override suspend fun selectFiles(id: ULong, files: List<UInt>): Download {
        this.files[id] = (this.files[id] ?: torrentFiles()).map { it.copy(selected = it.index in files) }
        return get(id)
    }

    override fun isBusy() = list().any { it.canPause }
    override suspend fun hold() = Unit
    override fun release() = Unit
    override suspend fun handOver(pieceSize: ULong): List<HandOver> = emptyList()
    override suspend fun takeBack(id: ULong, piece: FetchedPiece): Download = get(id)
    override suspend fun endHandOver() = Unit
    override suspend fun shutdown() = Unit

    private fun torrentFiles() = listOf(
        "README.txt" to 4 * KB,
        "standard/alpine-3.23-aarch64.iso" to 1100 * MB,
        "standard/alpine-3.23-x86_64.iso" to 1900 * MB,
        "virt/alpine-virt-3.23.iso" to 60 * MB,
        "virt/notes/Release notes for people who want to know everything in advance.pdf" to 0L,
    ).mapIndexed { index, (path, size) -> TorrentFile(index.toUInt(), path, size.toULong(), 0u, selected = index != 3) }

    companion object {
        fun scene(name: String): List<Download> = when (name) {
            "empty" -> emptyList()
            "extreme" -> extreme()
            "waiting" -> mixed().map { if (it.state == DownloadState.DOWNLOADING) it.copy(state = DownloadState.QUEUED, speed = 0u).described() else it }
            else -> mixed()
        }

        private fun mixed() = listOf(
            demo(1, "holiday-2026.zip", DownloadState.COMPLETED, 812 * MB, 812 * MB, verified = true),
            demo(2, "old-backup.tar.gz", DownloadState.FAILED, 4 * GB, 0, error = "the server answered 404 Not Found"),
            demo(3, "lecture-07-compilers.mkv", DownloadState.PAUSED, 1200 * MB, 540 * MB),
            demo(4, "Alpine Images 3.23", DownloadState.SEEDING, 3 * GB, 3 * GB, kind = Kind.TORRENT, sending = 1100 * KB, sent = 1240 * MB, verified = true),
            demo(5, "museum-scans-1890-1920.tar", DownloadState.DOWNLOADING, 18 * GB, 7 * GB, speed = 2600 * KB, priority = Priority.LOW, limit = 3 * MB),
            demo(6, "debian-13.2.0-amd64-DVD-1.iso", DownloadState.DOWNLOADING, 4 * GB, 1200 * MB, speed = 10800 * KB, kind = Kind.TORRENT, sending = 300 * KB, sent = 90 * MB),
            demo(7, "ubuntu-26.04-desktop-amd64.iso", DownloadState.DOWNLOADING, 5700 * MB, 2900 * MB, speed = 17100 * KB, priority = Priority.HIGH),
            demo(8, "annual-report-2026.pdf", DownloadState.QUEUED, 0, 0, known = false),
            demo(12, "How the glass plates were restored.webm", DownloadState.DOWNLOADING, 310 * MB, 120 * MB, speed = 4200 * KB, kind = Kind.MEDIA),
            demo(9, "season-recap.mp4", DownloadState.QUEUED, 1900 * MB, 0).copy(startAt = 1_900_000_000u, statusText = "Starts at 02:00", summary = "Starts at 02:00 · 0 B of 1.9 GB"),
            demo(10, "course-material.7z", DownloadState.FAILED, 700 * MB, 420 * MB, error = "the server answered 403 Forbidden")
                .copy(needsNewLink = true, page = "https://course.example.org/week-7"),
            demo(11, "old-photos.zip", DownloadState.COMPLETED, 80 * MB, 80 * MB).copy(
                error = "Not unpacked: the archive needs a password",
                summary = "80.0 MB · Not unpacked: the archive needs a password",
            ),
        )

        private fun extreme() = List(292) { index ->
            demo(index + 1, "photo-${1000 + index}.jpg", DownloadState.COMPLETED, 3 * MB + index * KB, 3 * MB + index * KB)
        } + listOf(
            demo(293, "empty.txt", DownloadState.COMPLETED, 0, 0),
            demo(294, "backup.img", DownloadState.DOWNLOADING, 5 * TB, 3 * GB, speed = 320 * KB),
            demo(295, "live-stream.ts", DownloadState.DOWNLOADING, 0, 35 * MB, speed = 900 * KB, known = false),
            demo(296, "a".repeat(180) + ".tar.gz", DownloadState.FAILED, 9 * GB, 8 * GB, error = "cannot write the file: Input/output error"),
            demo(297, "تقرير الاجتماع السنوي 2026.pdf", DownloadState.COMPLETED, 2 * MB, 2 * MB),
            demo(298, "বাংলা বইয়ের সংগ্রহ (সম্পূর্ণ).zip", DownloadState.PAUSED, 80 * GB, 79 * GB + 999 * MB),
            demo(299, "fast.bin", DownloadState.DOWNLOADING, 900 * GB, 450 * GB, speed = 1180 * MB, priority = Priority.HIGH),
            demo(300, "one-byte", DownloadState.DOWNLOADING, 1, 0, speed = 0),
        )
    }
}

private fun demo(
    id: Int,
    name: String,
    state: DownloadState,
    total: Long,
    done: Long,
    speed: Long = 0,
    kind: Kind = Kind.HTTP,
    priority: Priority = Priority.NORMAL,
    sending: Long = 0,
    sent: Long = 0,
    verified: Boolean = false,
    error: String? = null,
    known: Boolean = true,
    limit: Long = 0,
    url: String = if (kind == Kind.TORRENT) "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=$name" else "https://releases.example.org/files/$name",
) = Download(
    id = id.toULong(),
    url = url,
    filename = name,
    directory = Folders.downloads.path,
    path = "${Folders.downloads.path}/$name",
    state = state,
    canPause = false,
    canResume = false,
    canCancel = false,
    hasFile = false,
    kind = kind,
    priority = priority,
    sources = 2u,
    uploaded = sent.toULong(),
    uploadSpeed = sending.toULong(),
    verified = verified,
    total = total.toULong().takeIf { known },
    downloaded = done.toULong(),
    fraction = null,
    speed = speed.toULong(),
    etaSeconds = null,
    connections = if (state == DownloadState.DOWNLOADING) 8u else 0u,
    resumable = true,
    speedLimit = limit.toULong(),
    error = error,
    createdAt = (1_798_000_000 + id * 600).toULong(),
    finishedAt = (1_798_100_000 + id * 600).toULong().takeIf { state == DownloadState.COMPLETED || state == DownloadState.SEEDING },
    statusText = "",
    sizeText = "",
    speedText = "",
    etaText = "",
    uploadText = "",
    summary = "",
    category = demoCategories.find { name.substringAfterLast('.', "").lowercase() in it.extensions }?.id,
    startAt = null,
    page = null,
    needsNewLink = false,
    isPage = false,
    unpacked = null,
).described()

private val demoCategories = listOf(
    Category("video", "Videos", "Videos", listOf("mp4", "mkv", "webm", "mov", "avi", "ts")),
    Category("music", "Music", "Music", listOf("mp3", "m4a", "flac", "ogg", "opus", "wav")),
    Category("picture", "Pictures", "Pictures", listOf("jpg", "jpeg", "png", "gif", "webp")),
    Category("document", "Documents", "Documents", listOf("pdf", "epub", "docx", "txt")),
    Category("program", "Programs", "Programs", listOf("exe", "dmg", "deb", "apk")),
    Category("archive", "Archives", "Archives", listOf("zip", "rar", "7z", "tar", "gz", "iso", "img")),
)

/** Everything that follows from the state and the numbers, as the engine would say it. */
fun Download.described(): Download {
    val active = state == DownloadState.CONNECTING || state == DownloadState.DOWNLOADING ||
        state == DownloadState.RETRYING || state == DownloadState.CHECKING || state == DownloadState.PROCESSING
    val finished = state.isFinished
    val file = state == DownloadState.COMPLETED || state == DownloadState.SEEDING
    val status = when (state) {
        DownloadState.CONNECTING -> "Connecting…"
        DownloadState.FAILED, DownloadState.RETRYING -> listOfNotNull(state.title(), error).joinToString(": ")
        else -> state.title()
    }
    val all = total
    val size = when {
        file -> Format.size(downloaded)
        all != null -> "${Format.size(downloaded)} of ${Format.size(all)}"
        downloaded > 0uL -> Format.size(downloaded)
        else -> ""
    }
    val moving = state == DownloadState.DOWNLOADING
    val eta = if (moving && all != null && speed > 0uL) (all - downloaded) / speed else null
    val speedText = if (moving) Format.speed(speed) else ""
    val etaText = eta?.let { "${Format.duration(it.toLong())} left" }.orEmpty()
    val uploadText = if (uploadSpeed > 0uL) Format.speed(uploadSpeed) else ""
    val parts = when (state) {
        DownloadState.DOWNLOADING -> listOf(size, speedText, etaText)
        DownloadState.COMPLETED -> listOf(size)
        DownloadState.SEEDING -> listOf(status, size, "${Format.size(uploaded)} sent", uploadText)
        DownloadState.CANCELLED -> listOf(status)
        else -> listOf(status, size)
    }
    return copy(
        canPause = active || state == DownloadState.QUEUED || state == DownloadState.SEEDING,
        canResume = state == DownloadState.PAUSED || state == DownloadState.FAILED || state == DownloadState.CANCELLED,
        canCancel = active || state == DownloadState.QUEUED || state == DownloadState.PAUSED || state == DownloadState.FAILED,
        hasFile = file,
        fraction = when {
            all == null -> if (file) 1.0 else null
            all == 0uL -> 1.0
            else -> (downloaded.toDouble() / all.toDouble()).coerceAtMost(1.0)
        },
        etaSeconds = eta,
        statusText = status,
        sizeText = size,
        speedText = speedText,
        etaText = etaText,
        uploadText = uploadText,
        summary = parts.filter(String::isNotEmpty).joinToString(" · "),
        error = error.takeIf { !finished || state == DownloadState.FAILED },
    )
}

private fun DownloadState.title() = name.lowercase().replaceFirstChar(Char::titlecase)
