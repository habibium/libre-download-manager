package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Category
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.EngineStatus
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.MediaFormat
import io.github.habibium.libredownloadmanager.engine.MediaSettings
import io.github.habibium.libredownloadmanager.engine.Priority
import io.github.habibium.libredownloadmanager.engine.ProxyMode
import io.github.habibium.libredownloadmanager.engine.ProxySettings
import io.github.habibium.libredownloadmanager.engine.Settings
import io.github.habibium.libredownloadmanager.engine.TimeWindow

fun download(
    id: Int = 1,
    state: DownloadState = DownloadState.DOWNLOADING,
    filename: String = "file-$id.bin",
    downloaded: Int = 0,
    total: Int? = 100,
    speed: Int = 0,
    uploadSpeed: Int = 0,
) = Download(
    id = id.toULong(),
    url = "https://example.com/$filename",
    filename = filename,
    directory = "/storage/emulated/0/Download",
    path = "/storage/emulated/0/Download/$filename",
    state = state,
    canPause = !state.isFinished && state != DownloadState.PAUSED,
    canResume = state == DownloadState.PAUSED || state == DownloadState.FAILED || state == DownloadState.CANCELLED,
    canCancel = state != DownloadState.COMPLETED && state != DownloadState.CANCELLED,
    hasFile = state == DownloadState.COMPLETED || state == DownloadState.SEEDING,
    kind = if (state == DownloadState.SEEDING) Kind.TORRENT else Kind.HTTP,
    priority = Priority.NORMAL,
    sources = 1u,
    uploaded = 0u,
    uploadSpeed = uploadSpeed.toULong(),
    verified = false,
    total = total?.toULong(),
    downloaded = downloaded.toULong(),
    fraction = total?.let { downloaded.toDouble() / it },
    speed = speed.toULong(),
    etaSeconds = null,
    connections = 1u,
    resumable = true,
    speedLimit = 0u,
    error = null,
    createdAt = 0u,
    finishedAt = null,
    statusText = state.name,
    sizeText = "$downloaded B",
    speedText = "",
    etaText = "",
    uploadText = "",
    summary = "${state.name} $downloaded",
    category = null,
    startAt = null,
    page = null,
    needsNewLink = false,
    isPage = false,
    unpacked = null,
)

val sampleSettings = Settings(
    downloadDir = "/storage/emulated/0/Download",
    connections = 8u,
    maxConcurrent = 3u,
    speedLimit = 0u,
    maxRetries = 8u,
    useMirrors = true,
    githubProxies = emptyList(),
    uploadLimit = 0u,
    seedRatio = 100u,
    torrentPort = 0u,
    torrentUpnp = false,
    extraTrackers = false,
    trackerLists = emptyList(),
    proxy = ProxySettings(ProxyMode.SYSTEM, "", listOf("<local>")),
    categories = listOf(
        Category("video", "Videos", "Videos", listOf("mp4", "mkv")),
        Category("archive", "Archives", "Archives", listOf("zip")),
    ),
    sortIntoFolders = false,
    unpack = false,
    deleteUnpacked = false,
    downloadHours = TimeWindow(false, 127u, 60u, 420u),
    slowHours = TimeWindow(false, 127u, 540u, 1020u),
    slowNow = false,
    slowLimit = 1_000_000u,
    media = MediaSettings(MediaFormat.BEST, null, emptyList(), true),
)

val freeStatus = EngineStatus(waitsUntil = null, isSlow = false)
