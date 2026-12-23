package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState
import io.github.habibium.libredownloadmanager.engine.Kind
import io.github.habibium.libredownloadmanager.engine.Priority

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
)
