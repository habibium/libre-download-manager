package io.github.habibium.libredownloadmanager

import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.DownloadState

fun download(
    id: Int = 1,
    state: DownloadState = DownloadState.DOWNLOADING,
    filename: String = "file-$id.bin",
    downloaded: Int = 0,
    total: Int? = 100,
    speed: Int = 0,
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
    summary = "${state.name} $downloaded",
)
