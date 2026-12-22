import Testing

@testable import LdmKit

struct LinksTests {
    @Test(arguments: [
        "https://example.com", "http://example.com/a.iso?x=1#f", "HTTPS://EXAMPLE.COM/a", "http://[::1]:80/",
    ])
    func webLinks(_ link: String) {
        #expect(Links.isLink(link))
    }

    @Test(arguments: [
        "", "example.com/a", "ftp://example.com/a", "https://", "https:///a", "https://a b", "https://?a",
        "file:///etc",
    ])
    func otherText(_ text: String) {
        #expect(!Links.isLink(text))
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
            Links.lines(of: " ftp://a.test/1\r\n\r\nhello world \nftp://a.test/1") == ["ftp://a.test/1", "hello world"])
    }
}

struct SpeedTextTests {
    @Test func writesLikeTheEngine() {
        #expect(SpeedText.format(0) == "0 B/s")
        #expect(SpeedText.format(1_000) == "1.0 kB/s")
        #expect(SpeedText.format(999_949) == "999.9 kB/s")
        #expect(SpeedText.format(999_950) == "1.0 MB/s")
        #expect(SpeedText.format(2_500_000_000) == "2.5 GB/s")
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
        #expect(field.text == "500.0 kB/s")
        field.text = "nonsense"
        #expect(field.value == nil)
        field.tidy()
        #expect(field.text == "500.0 kB/s")
    }
}
