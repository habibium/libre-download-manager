import Foundation
import LDMEngine
import LdmKit

// The generated types and those of the apps have the same names and nearly the same content.

extension LdmKit.DownloadState {
    init(_ state: LDMEngine.DownloadState) {
        self =
            switch state {
            case .queued: .queued
            case .connecting: .connecting
            case .downloading: .downloading
            case .retrying: .retrying
            case .checking: .checking
            case .paused: .paused
            case .seeding: .seeding
            case .completed: .completed
            case .failed: .failed
            case .cancelled: .cancelled
            }
    }
}

extension DownloadPriority {
    init(_ priority: LDMEngine.Priority) {
        self =
            switch priority {
            case .low: .low
            case .normal: .normal
            case .high: .high
            }
    }
}

extension LDMEngine.Priority {
    init(_ priority: DownloadPriority) {
        self =
            switch priority {
            case .low: .low
            case .normal: .normal
            case .high: .high
            }
    }
}

extension LdmKit.Download {
    init(_ download: LDMEngine.Download) {
        self.init(
            id: download.id, url: download.url, filename: download.filename, directory: download.directory,
            state: .init(download.state), total: download.total, downloaded: download.downloaded,
            speed: download.speed, connections: Int(download.connections), resumable: download.resumable,
            speedLimit: download.speedLimit, error: download.error,
            createdAt: Date(timeIntervalSince1970: TimeInterval(download.createdAt)),
            finishedAt: download.finishedAt.map { Date(timeIntervalSince1970: TimeInterval($0)) },
            kind: download.kind == .torrent ? .torrent : .http, priority: .init(download.priority),
            uploadSpeed: download.uploadSpeed, isVerified: download.verified,
            text: DisplayText(
                engineStatus: download.statusText, size: download.sizeText, speed: download.speedText,
                eta: download.etaText, upload: download.uploadText, summary: download.summary))
    }
}

extension EngineSettings {
    init(_ settings: LDMEngine.Settings) {
        self.init(
            downloadDirectory: settings.downloadDir, connections: Int(settings.connections),
            maxConcurrent: Int(settings.maxConcurrent), speedLimit: settings.speedLimit,
            maxRetries: Int(settings.maxRetries), usesMirrors: settings.useMirrors,
            githubProxies: settings.githubProxies, uploadLimit: settings.uploadLimit,
            seedRatio: Int(settings.seedRatio), torrentPort: Int(settings.torrentPort), usesUPnP: settings.torrentUpnp)
    }
}

extension LdmKit.DownloadDetails {
    init(_ details: LDMEngine.DownloadDetails) {
        self.init(
            map: Array(details.map), speedHistory: details.speedHistory, uploadHistory: details.uploadHistory,
            connections: details.connections.map { .init(position: $0.position, speed: $0.speed) },
            sources: details.sources.map(LdmKit.Source.init), averageSpeed: details.averageSpeed,
            peakSpeed: details.peakSpeed, activeSeconds: details.activeSeconds, checksum: details.checksum,
            torrent: details.torrent.map(LdmKit.TorrentDetails.init))
    }
}

extension LdmKit.Source {
    init(_ source: LDMEngine.Source) {
        let role: Role =
            switch source.role {
            case .origin: .origin
            case .mirror: .mirror
            case .proxy: .proxy
            }
        let state: State =
            switch source.state {
            case .idle: .idle
            case .active: .active
            case .slow: .slow
            case .failed: .failed
            }
        self.init(
            host: source.host, role: role, state: state, connections: Int(source.connections), speed: source.speed,
            downloaded: source.downloaded, note: source.note)
    }
}

extension LdmKit.TorrentDetails {
    init(_ torrent: LDMEngine.TorrentDetails) {
        self.init(
            infoHash: torrent.infoHash, files: torrent.files.map(LdmKit.TorrentFile.init),
            peers: torrent.peers.map { peer in
                .init(
                    address: peer.address, client: peer.client, speed: peer.speed, uploadSpeed: peer.uploadSpeed,
                    progress: peer.progress)
            },
            knownPeers: Int(torrent.knownPeers), trackers: torrent.trackers)
    }
}

extension LdmKit.TorrentFile {
    init(_ file: LDMEngine.TorrentFile) {
        self.init(
            index: Int(file.index), path: file.path, size: file.size, downloaded: file.downloaded,
            selected: file.selected)
    }
}

extension LdmKit.TorrentPreview {
    init(_ preview: LDMEngine.TorrentPreview) {
        self.init(name: preview.name, files: preview.files.map(LdmKit.TorrentFile.init))
    }
}

extension Statistics {
    init(_ stats: LDMEngine.Stats) {
        self.init(
            speed: stats.speed, uploadSpeed: stats.uploadSpeed, speedHistory: stats.speedHistory,
            uploadHistory: stats.uploadHistory,
            hours: stats.hours.map { hour in
                .init(hour: hour.hour, downloaded: hour.downloaded, uploaded: hour.uploaded, files: Int(hour.files))
            },
            totalDownloaded: stats.totalDownloaded, totalUploaded: stats.totalUploaded, totalFiles: stats.totalFiles,
            freeSpace: stats.freeSpace)
    }
}

// Until the engine library has these itself. Its own ones are preferred, so this can go then.
extension LDMEngine.Engine {
    @_disfavoredOverload
    func selectFiles(id: UInt64, files: [UInt32]) async throws -> LDMEngine.Download {
        throw LdmKit.EngineError.isNotSupported
    }

    @_disfavoredOverload
    func inspectTorrent(url: String?, torrent: String?) async throws -> LDMEngine.TorrentPreview {
        throw LdmKit.EngineError.isNotSupported
    }
}
