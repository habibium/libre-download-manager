import Foundation
import Testing

@testable import LdmKit

struct LinksTests {
    @Test(arguments: [
        "https://example.com", "http://example.com/a.iso?x=1#f", "HTTPS://EXAMPLE.COM/a", "http://[::1]:80/",
        "ftp://example.com/a", "FTPS://example.com/a",
        "https://example.com/[001-120].jpg",
    ])
    func webLinks(_ link: String) {
        #expect(Links.isLink(link))
    }

    @Test(arguments: [
        "", "example.com/a", "gopher://example.com/a", "https://", "https:///a", "https://a b", "https://?a",
        "file:///etc",
    ])
    func otherText(_ text: String) {
        #expect(!Links.isLink(text))
    }

    @Test(arguments: [
        ("ftp://ada:se:c@ret@files.test:21/a@b:c", "ftp://ada:•••@files.test:21/a@b:c"),
        ("https://ada@a.test/", "https://ada@a.test/"),
        ("https://a.test/a:b@c", "https://a.test/a:b@c"),
        ("magnet:?xt=urn:btih:abc", "magnet:?xt=urn:btih:abc"),
    ])
    func passwordsAreNotShown(link: String, shown: String) {
        #expect(Links.withoutPassword(link) == shown)
    }

    @Test func magnetLinksNameATorrent() {
        let hash = "9f9165d9a281a9b8e782cd5176bbcc8256fd1871"
        #expect(Links.isLink("magnet:?xt=urn:btih:\(hash)"))
        #expect(Links.isLink("MAGNET:?dn=a+b&xt=urn:btih:\(hash)&tr=udp%3A%2F%2Ft.test"))
        for other in ["magnet:", "magnet:?dn=a", "magnet:?xt=urn:btih:", "magnet:?xt=urn:sha1:abc", "magnet"] {
            #expect(!Links.isLink(other), "\(other)")
        }
        #expect(Links.only(in: "magnet:?xt=urn:btih:\(hash)\nhttps://a.test/1")?.count == 2)
    }

    @Test func magnetLinksMayHaveAName() {
        func named(_ name: String) -> String? { Links.torrentName("magnet:?xt=urn:btih:abc&dn=\(name)&tr=x") }
        #expect(named("na%C3%AFve+file%20%26%20more.iso") == "naïve file & more.iso")
        #expect(named("") == nil)
        #expect(Links.torrentName("magnet:?xt=urn:btih:abc") == nil)
        #expect(Links.torrentName("https://a.test/dir/My%20File.torrent?key=1") == "My File")
    }

    @Test func torrentsAreKnownByTheirLink() {
        #expect(Links.isTorrent("magnet:?xt=urn:btih:abc"))
        #expect(Links.isTorrent("https://a.test/x.TORRENT?key=1#top"))
        #expect(!Links.isTorrent("https://a.test/x.iso?from=y.torrent"))
        #expect(!Links.isTorrent("x.torrent"))
    }

    @Test func findsLinksInProseAndLists() {
        #expect(
            Links.find(in: "see https://a.test/1 and\nhttps://a.test/2 https://a.test/1")
                == ["https://a.test/1", "https://a.test/2"])
        #expect(Links.find(in: "# comment\r\nhttps://a.test/1\r\n") == ["https://a.test/1"])
        #expect(Links.find(in: "nothing here").isEmpty)
    }

    @Test func proseIsNotAListOfLinks() {
        #expect(Links.only(in: " https://a.test/1 \n\nhttps://a.test/2\n")?.count == 2)
        #expect(Links.only(in: "see https://a.test/1") == nil)
        #expect(Links.only(in: "https://a.test/1\npassword") == nil)
        #expect(Links.only(in: " \n ") == nil)
    }

    @Test func linesKeepWhatWasTyped() {
        #expect(
            Links.lines(of: " sftp://a.test/1\r\n\r\nhello world \nsftp://a.test/1") == [
                "sftp://a.test/1", "hello world",
            ])
    }
}

struct SpeedTextTests {
    @Test func writesLikeTheEngine() {
        #expect(SpeedText.format(0) == "0\u{a0}B/s")
        #expect(SpeedText.format(1_000) == "1.0\u{a0}kB/s")
        #expect(SpeedText.format(999_949) == "999.9\u{a0}kB/s")
        #expect(SpeedText.format(999_950) == "1.0\u{a0}MB/s")
        #expect(SpeedText.format(2_500_000_000) == "2.5\u{a0}GB/s")
    }

    @Test func aUnitCanBeLeftOut() {
        #expect(SpeedText.parse("2.5", current: 1_000_000) == 2_500_000)
        #expect(SpeedText.parse(" 800 ", current: 500_000) == 800_000)
        #expect(SpeedText.parse("1.5 MB/s", current: 500_000) == 1_500_000)
        #expect(SpeedText.parse("1,5 mb", current: 500_000) == 1_500_000)
        #expect(SpeedText.parse("300k") == 300_000)
        #expect(SpeedText.parse("1MiB") == 1_048_576)
    }

    @Test(arguments: [1_000, 123_000, 1_000_000, 2_500_000_000])
    func whatIsShownParsesBack(_ speed: UInt64) {
        #expect(SpeedText.parse(SpeedText.format(speed), current: 1) == speed)
    }

    @Test func nonsenseIsRefusedAndExtremesAreCapped() {
        for text in ["fast", "", "-5k", "1.2.3k", "MB", "5 parsecs", "."] {
            #expect(SpeedText.parse(text) == nil, "\(text)")
        }
        #expect(SpeedText.parse("0") == 1_000)
        #expect(SpeedText.parse("99999999999999999999 GB/s") == 10_000_000_000)
    }

    @Test func theFieldTidiesWhatWasTyped() {
        var field = SpeedLimitField()
        #expect(field.value == 0)
        field.isOn = true
        #expect(field.value == 1_000_000)
        field.text = "500k"
        #expect(field.value == 500_000)
        field.tidy()
        #expect(field.text == "500.0\u{a0}kB/s")
        field.text = "nonsense"
        #expect(field.value == nil)
        field.tidy()
        #expect(field.text == "500.0\u{a0}kB/s")
    }
}

struct FormatTests {
    @Test func playingTimesLookLikeThoseOfPlayers() {
        #expect([0, 59, 635, 3_727].map(Format.playingTime) == ["0:00", "0:59", "10:35", "1:02:07"])
    }

    @Test func momentsNameTheDayOnlyIfItMatters() {
        let now = Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: 26, hour: 22))!
        let time = now.addingTimeInterval(3 * 3600).formatted(date: .omitted, time: .shortened)
        #expect(Format.moment(now.addingTimeInterval(3 * 3600), now: now) == time)
        let later = Format.moment(now.addingTimeInterval(51 * 3600), now: now)
        #expect(later.hasSuffix(time) && later.count > time.count)
        #expect(Format.moment(now.addingTimeInterval(20 * 86_400), now: now).contains("2027"))
    }

    /// Spaces that do not break as "_".
    private func shown(_ text: String) -> String { text.replacing("\u{a0}", with: "_") }

    @Test func unitsStayWithTheirNumbers() {
        #expect(
            shown(Format.unbreakable("22.4 MB of 30.0 MB · 3.0 MB/s · 7 s left"))
                == "22.4_MB of 30.0_MB · 3.0_MB/s · 7_s_left")
        #expect(shown(Format.unbreakable("2 min 10 s left")) == "2_min 10_s_left")
        #expect(shown(Format.unbreakable("Failed: the server answered 404 Not Found")).contains("404 Not"))
        #expect(Format.unbreakable("") == "")
        #expect(Format.unbreakable("Paused") == "Paused")
    }

    @Test func durations() {
        let cases: [(UInt64, String)] = [
            (0, "0_s"), (59, "59_s"), (130, "2_min_10_s"), (660, "11_min"), (3_600, "1_h"), (5_400, "1_h_30_min"),
            (100_000, "1_d_3_h"), (172_800, "2_d"),
        ]
        for (seconds, text) in cases { #expect(shown(Format.duration(seconds)) == text) }
    }

    @Test func percentagesDoNotLie() {
        #expect(shown(Format.percent(0)) == "0_%")
        #expect(shown(Format.percent(0.004)) == "under 1_%")
        #expect(shown(Format.percent(0.999)) == "99_%")
        #expect(shown(Format.percent(1)) == "100_%")
    }
}

struct ChecksumTests {
    private let sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"

    @Test func theLengthTellsTheKind() throws {
        for (length, kind) in [(32, "MD5"), (40, "SHA-1"), (64, "SHA-256"), (128, "SHA-512")] {
            #expect(try Checksum.read(String(repeating: "aB", count: length / 2))?.kind == kind)
        }
        #expect(try Checksum.read(sha256.uppercased())?.value == "sha256:\(sha256)")
        #expect(try Checksum.read(" \n") == nil)
    }

    @Test func usualWaysToPublishOneAreUnderstood() throws {
        for text in [
            "sha256:\(sha256)", "SHA-256: \(sha256)", "\(sha256)  debian-13.iso", "\(sha256) *deadbeef.iso\n",
            "SHA256 (debian-13.iso) = \(sha256)", "sha256-n4bQgYhMfWWaL+qgxVrQFaO/TxsrC4Is0V1sFbDwCgg=",
        ] {
            #expect(try Checksum.read(text)?.value == "sha256:\(sha256)", "\(text)")
        }
    }

    @Test func whatIsWrongIsExplained() {
        let cases = [
            String(sha256.dropFirst()): "63 of the 64 characters of SHA-256",
            "md5:\(sha256)": "This is as long as SHA-256",
            "sha256:": "Not a checksum",
            "sha512:9f86d0818": "9 of the 128 characters of SHA-512",
            "see the website": "Not a checksum",
            String(repeating: "a", count: 96): "SHA-384 cannot be checked",
            String(repeating: "a", count: 200): "Not a checksum",
        ]
        for (text, problem) in cases {
            #expect(throws: EngineError(problem), "\(text)") { try Checksum.read(text) }
        }
    }

    @Test func kindsHaveANamePeopleKnow() {
        #expect(Checksum.display("sha256:abc") == ("SHA-256", "abc"))
        #expect(Checksum.display("blake3:abc") == ("blake3", "abc"))
        #expect(Checksum.display("abc") == ("Checksum", "abc"))
    }
}

struct AdviceTests {
    @Test func theFirstStepFitsTheReason() {
        let cases: [(String, Advice.Step)] = [
            ("the server answered 403 Forbidden", .openPage), ("the server answered 404 Not Found", .openPage),
            ("the server answered 503 Service Unavailable", .retry),
            ("the server returned a web page instead of the file", .openPage),
            ("the server now offers a different file", .startOver),
            ("No space left on device (os error 28)", .freeSpace), ("the disk is full", .freeSpace),
            ("Permission denied (os error 13)", .chooseFolder),
            ("Operation not permitted (os error 1)", .chooseFolder),
            ("the download folder is not available", .retry),
            ("the file does not match its SHA-256 checksum", .startOver),
            ("the certificate of a.test has expired", .openPage),
            ("cannot connect to 404.test: Connection refused", .retry), ("something new", .retry),
        ]
        for (error, step) in cases { #expect(Advice.on(error).steps.first == step, "\(error)") }
        #expect(Advice.on("nobody who has this file is online right now") == .nobodyOnline)
        #expect(Advice.on("the torrent file is gone, add it once more") == .torrentGone)
    }

    @Test func onlyPossibleStepsAreOffered() {
        var failed = download(1, .failed, error: "Permission denied (os error 13)")
        #expect(failed.advice(.computer).steps == [.chooseFolder, .retry])
        #expect(failed.advice(.phone).steps == [.retry])
        #expect(failed.reason == "Permission denied")
        failed.error = "File too large (os error 27)"
        #expect(failed.advice(.phone).steps == [.retry])
        failed.error = "the server answered 404 Not Found"
        failed.url = "magnet:?xt=urn:btih:abc"
        #expect(failed.advice(.computer).steps == [.retry])
        #expect(failed.reason == "The server answered 404 Not Found")
    }

    @Test func anExpiredLinkIsRenewedWhereItCameFrom() {
        var failed = download(1, .failed, error: "the server answered 403 Forbidden")
        failed.needsNewLink = true
        #expect(failed.advice(.computer).steps == [.enterLink, .retry])
        #expect(failed.advice(.phone).steps == [.enterLink, .openPage, .retry])
        failed.page = "https://a.test/page"
        #expect(failed.pageToOpen == "https://a.test/page")
        #expect(failed.advice(.computer).steps == [.newLink, .enterLink, .retry])
        #expect(failed.advice(.phone).steps == [.enterLink, .openPage, .retry])
        failed.awaitsLink = true
        #expect(failed.request == "Click the download in the browser")
        #expect(failed.advice(.computer).steps == [.stopWaiting, .enterLink])
        failed.page = "file:///etc/passwd"
        #expect(failed.pageToOpen == failed.url)
    }

    @Test func videosAndLoginsHaveStepsOfTheirOwn() {
        var failed = download(1, .failed, error: "the server answered 401 Unauthorized")
        #expect(failed.advice(.phone).steps == [.addLogin, .openPage, .retry])
        failed.error = "the server wants a name and a password (530)"
        failed.needsNewLink = true
        #expect(failed.advice(.computer).steps == [.addLogin, .enterLink, .retry])
        failed.needsNewLink = false
        failed.error = "the proxy refuses the name or password"
        #expect(failed.advice(.computer).steps == [.checkProxy, .retry])
        #expect(failed.advice(.phone).steps == [.retry])
        failed.kind = .media
        failed.error = "this video needs FFmpeg, which is not there"
        #expect(failed.advice(.computer).steps == [.getPrograms, .retry])
        failed.error = "this video is protected against copying (DRM)"
        #expect(failed.advice(.computer).steps == [.retry, .openPage])
        failed.error = "the site refuses. It may want a login"
        #expect(failed.advice(.computer).steps == [.openPage, .retry])
        failed.error = "the programs for videos are missing"
        #expect(failed.advice(.computer).steps == [.getPrograms, .retry])
        #expect(failed.advice(.phone).steps == [.retry])
        failed.error = "the site wants you to log in for this video"
        #expect(failed.advice(.computer).steps == [.openPage, .retry])
    }
}
