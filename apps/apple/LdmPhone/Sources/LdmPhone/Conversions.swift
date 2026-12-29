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
            case .processing: .processing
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
            kind: .init(download.kind), priority: .init(download.priority),
            uploadSpeed: download.uploadSpeed, isVerified: download.verified,
            text: DisplayText(
                engineStatus: download.statusText, size: download.sizeText, speed: download.speedText,
                eta: download.etaText, upload: download.uploadText, summary: download.summary))
        category = download.category
        startAt = download.startAt.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        page = download.page
        needsNewLink = download.needsNewLink
        isPage = download.isPage
        unpacked = download.unpacked
    }
}

extension DownloadKind {
    init(_ kind: LDMEngine.Kind) {
        self =
            switch kind {
            case .http: .http
            case .torrent: .torrent
            case .media: .media
            }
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
        usesMoreTrackers = settings.extraTrackers
        trackerLists = settings.trackerLists
        proxy = LdmKit.ProxySettings(
            mode: .init(settings.proxy.mode), url: settings.proxy.url, bypass: settings.proxy.bypass)
        categories = settings.categories.map(FileCategory.init)
        sortsIntoFolders = settings.sortIntoFolders
        unpacks = settings.unpack
        deletesUnpacked = settings.deleteUnpacked
        downloadHours = LdmKit.TimeWindow(settings.downloadHours)
        slowHours = LdmKit.TimeWindow(settings.slowHours)
        slowNow = settings.slowNow
        slowLimit = settings.slowLimit
    }
}

extension LDMEngine.SettingsChange {
    init(_ change: LdmKit.SettingsChange) {
        self.init(
            downloadDir: change.downloadDirectory, connections: change.connections.map { UInt32($0) },
            maxConcurrent: change.maxConcurrent.map { UInt32($0) }, speedLimit: change.speedLimit,
            maxRetries: change.maxRetries.map { UInt32($0) }, useMirrors: change.usesMirrors,
            githubProxies: change.githubProxies, uploadLimit: change.uploadLimit,
            seedRatio: change.seedRatio.map { UInt32($0) }, torrentPort: change.torrentPort.map { UInt16($0) },
            torrentUpnp: change.usesUPnP, extraTrackers: change.usesMoreTrackers, trackerLists: change.trackerLists,
            proxy: change.proxy.map(LDMEngine.ProxySettings.init),
            categories: change.categories?.map(LDMEngine.Category.init), sortIntoFolders: change.sortsIntoFolders,
            unpack: change.unpacks, deleteUnpacked: change.deletesUnpacked,
            downloadHours: change.downloadHours.map(LDMEngine.TimeWindow.init),
            slowHours: change.slowHours.map(LDMEngine.TimeWindow.init), slowNow: change.slowNow,
            slowLimit: change.slowLimit)
    }
}

extension LdmKit.EngineStatus {
    init(_ status: LDMEngine.EngineStatus) {
        self.init(
            waitsUntil: status.waitsUntil.map { Date(timeIntervalSince1970: TimeInterval($0)) }, isSlow: status.isSlow)
    }
}

extension LdmKit.TimeWindow {
    init(_ window: LDMEngine.TimeWindow) {
        self.init(isOn: window.isOn, days: window.days, from: Int(window.from), to: Int(window.to))
    }
}

extension LDMEngine.TimeWindow {
    init(_ window: LdmKit.TimeWindow) {
        self.init(isOn: window.isOn, days: window.days, from: UInt16(window.from), to: UInt16(window.to))
    }
}

extension FileCategory {
    init(_ category: LDMEngine.Category) {
        self.init(
            id: category.id, name: category.name, folder: category.folder, extensions: category.extensions)
    }
}

extension LDMEngine.Category {
    init(_ category: FileCategory) {
        self.init(
            id: category.id, name: category.name, folder: category.folder, extensions: category.extensions)
    }
}

extension LdmKit.ProxyMode {
    init(_ mode: LDMEngine.ProxyMode) {
        self =
            switch mode {
            case .system: .system
            case .none: .none
            case .manual: .manual
            }
    }
}

extension LDMEngine.ProxySettings {
    init(_ proxy: LdmKit.ProxySettings) {
        let mode: LDMEngine.ProxyMode =
            switch proxy.mode {
            case .system: .system
            case .none: .none
            case .manual: .manual
            }
        self.init(mode: mode, url: proxy.url, bypass: proxy.bypass)
    }
}

extension LdmKit.Login {
    init(_ login: LDMEngine.Login) {
        self.init(host: login.host, username: login.username)
    }
}

extension FoundLink {
    init(_ link: LDMEngine.Link) {
        let kind: LdmKit.LinkKind =
            switch link.kind {
            case .file: .file
            case .torrent: .torrent
            case .media: .media
            case .page: .page
            }
        self.init(url: link.url, kind: kind, filename: link.filename, category: link.category, label: link.label)
    }
}

extension LDMEngine.QueueMove {
    init(_ place: LdmKit.QueueMove) {
        self =
            switch place {
            case .first: .first
            case .earlier: .earlier
            case .later: .later
            case .last: .last
            }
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
