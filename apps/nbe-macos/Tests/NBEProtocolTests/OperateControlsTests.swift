import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// The operate mode's controls (`--operate`, the goal of 2026-12-18): what
/// each one sends, against the catalog the control plane exports.
final class OperateControlsTests: XCTestCase {
    private let nameTpl = ShowStateView.Template(id: "tpl_name", kind: "lowerThirdName",
                                              fields: [.init(name: "name", label: "Name"), .init(name: "role", label: "Role")])
    private let banner = ShowStateView.Template(id: "tpl_banner", kind: "breakingBanner")

    func testAGraphicIsNotSentWithoutItsFirstField() {
        XCTAssertNil(GraphicControl.show(nameTpl, values: ["name": "  ", "role": "Studio"]), "no name: nothing to show")
        XCTAssertEqual(GraphicControl.show(nameTpl, values: ["name": " Alex Rivera ", "role": ""]),
                       .graphicShow(templateId: "tpl_name", fields: ["name": "Alex Rivera"]),
                       "trimmed, and an empty field is left out")
        XCTAssertEqual(GraphicControl.show(nameTpl, values: ["name": "Alex", "role": "Studio", "stray": "x"]),
                       .graphicShow(templateId: "tpl_name", fields: ["name": "Alex", "role": "Studio"]),
                       "only the template's own fields")
    }

    func testABreakingBannerIsBreakingShowAndItsHideIsBreakingHide() {
        XCTAssertEqual(GraphicControl.fields(banner).map(\.name), ["headline", "subhead"], "the class's fields when none are declared")
        XCTAssertEqual(GraphicControl.show(banner, values: ["headline": "On air", "subhead": ""]),
                       .breakingShow(headline: "On air", subhead: nil))
        XCTAssertEqual(GraphicControl.hide(banner), .breakingHide)
        XCTAssertEqual(GraphicControl.hide(nameTpl), .graphicHide(templateId: "tpl_name"))
    }

    func testOnAirReadsTheShowsGraphicsAndItsBreakingFlag() throws {
        let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"""
        {"graphics":[{"elementId":"rt","templateId":"tpl_name"}],"breakingVisible":true}
        """#.utf8))
        XCTAssertTrue(GraphicControl.onAir(nameTpl, show: show))
        XCTAssertTrue(GraphicControl.onAir(banner, show: show))
        XCTAssertFalse(GraphicControl.onAir(nameTpl, show: ShowStateView()))
    }

    func testAGuestConnectsByItsMediaPathAndIsInvitedToThePortalWithTheLinkInTheFragment() {
        XCTAssertEqual(GuestJoin.whipURL(guestId: "g1", port: 8889), "http://127.0.0.1:8889/g1/whip")
        XCTAssertEqual(GuestJoin.origin([:]), "http://127.0.0.1:8464",
                       "this Mac by default: a browser grants the camera to plain http only on loopback")
        XCTAssertEqual(GuestJoin.origin(["NBE_GUEST_PORT": "18464"]), "http://127.0.0.1:18464")
        XCTAssertEqual(GuestJoin.origin(["NBE_GUEST_ORIGIN": "https://show.example.org/", "NBE_GUEST_PORT": "1"]),
                       "https://show.example.org", "a tunnel's https address wins, its trailing slash dropped")
        XCTAssertEqual(GuestJoin.inviteURL(guestId: "g1", token: "a.b-_c", origin: "https://show.example.org"),
                       "https://show.example.org/guest#g=g1&t=a.b-_c", "the link rides the fragment, which no server is sent")
        XCTAssertEqual(GuestJoin.port(["NBE_WEBRTC_PORT": "18889"]), 18889)
        XCTAssertEqual(GuestJoin.port([:]), 8889)
    }

    func testAGuestLinkAnswerDecodesWithOrWithoutItsPosture() throws {
        let old = JSONValue.object(["guestId": "g1", "path": "g1", "jti": "8f0c", "token": "a.b.c",
                                    "expiresAt": "2026-12-19T07:00:00.000Z", "maxUses": 3])
        let info = try old.decode(GuestLinkInfo.self)
        XCTAssertEqual(info.token, "a.b.c")
        XCTAssertEqual(GuestInvite.words(info), "Invite copied: 3 joins, address hidden", "no posture: relay, the control plane's default")
        let direct = JSONValue.object(["guestId": "g1", "path": "g1", "jti": "8f0c", "token": "a.b.c",
                                       "expiresAt": "2026-12-19T07:00:00.000Z", "maxUses": 20, "posture": "direct"])
        XCTAssertEqual(GuestInvite.words(try direct.decode(GuestLinkInfo.self)), "Invite copied: 20 joins, trusted, direct")
        // What a second press on COPY INVITE hands out: never this Mac's address, nor one that is over.
        func link(_ posture: String, expires: String) throws -> GuestLinkInfo {
            try JSONDecoder().decode(GuestLinkInfo.self, from: Data(#"{"guestId":"g1","jti":"j","token":"t","expiresAt":"\#(expires)","maxUses":20,"posture":"\#(posture)"}"#.utf8))
        }
        let now = Date(timeIntervalSince1970: 1_800_000_000) // 2027-01-15T08:00:00Z
        XCTAssertTrue(GuestInvite.again(try link("relay", expires: "2027-01-15T08:30:00.000Z"), now: now))
        XCTAssertFalse(GuestInvite.again(try link("relay", expires: "2027-01-15T08:04:00.000Z"), now: now))
        XCTAssertFalse(GuestInvite.again(try link("direct", expires: "2027-01-15T08:30:00.000Z"), now: now))
        XCTAssertFalse(GuestInvite.again(nil, now: now))
    }

    /// Each join and each reconnect spends a use (row 19), so the board's
    /// link asks for the most §9.6.1 allows (`LINK_USES_MAX` = 20); a click
    /// keeps this Mac's address hidden, and only the menu's trusted invite
    /// asks for a direct link.
    func testABoardLinkCarriesEnoughUsesAndHidesTheAddressUnlessTrusted() {
        XCTAssertEqual(ShellCommand.guestLink(guestId: "g1").payload["maxUses"], .number(20))
        XCTAssertEqual(ShellCommand.guestLink(guestId: "g1").payload["guestId"], .string("g1"))
        XCTAssertEqual(ShellCommand.guestLink(guestId: "g1").payload["posture"], .string("relay"))
        XCTAssertEqual(ShellCommand.guestLink(guestId: "g1", trusted: true).payload["posture"], .string("direct"))
    }

    func testOverlayButtonsReadAsWords() {
        XCTAssertEqual(OverlayLabel.of("ol_logo"), "LOGO")
        XCTAssertEqual(OverlayLabel.of("lower_third"), "LOWER THIRD")
    }

    /// Every command the operating board can send is one the catalog accepts,
    /// and the admin role it connects as may send each.
    func testEveryOperateCommandIsAcceptedAndAdminMaySendIt() throws {
        let catalog = try CommandCatalog.bundled()
        var commands: [ShellCommand] = [
            .take(transition: .cut, durationFrames: nil), .take(transition: .mix, durationFrames: 15),
            .take(transition: .wipe, durationFrames: 20), .viewFtb(on: true), .viewFtb(on: false),
            .viewFallback(reason: "operator"), .showStart, .showStop(force: false),
            .recordStart(outputId: nil), .recordStop, .streamStart(outputId: nil), .streamStop,
            .soundboardPlay(assetId: "hit_soft"), .soundboardStopAll, .previewSet(itemRef: "A2"), .cut(itemRef: "A2"),
            .overlayShow(overlayId: "ol_logo"), .overlayHide(overlayId: "ol_logo"),
            .tickerOverride(items: [.init("One"), .init("Two")]), .tickerSource(.mixed), .tickerSkip(id: "a:1", skipped: true), .tickerSet(.speed(nil)),
            .tickerFeedSet(url: "https://example.com/rss"), .tickerRefresh,
            .guestConnect(guestId: "g1", whipUrl: GuestJoin.whipURL(guestId: "g1", port: 8889)),
            .guestDisconnect(guestId: "g1"), .guestMute(guestId: "g1", muted: true), .guestBackstage(guestId: "g1", backstage: true), .guestMessage(guestId: "g1", text: "Please wrap up"), .guestLink(guestId: "g1"),
            .breakingHide, .graphicHide(templateId: "tpl_name"),
        ]
        commands += [GraphicControl.show(nameTpl, values: ["name": "Alex", "role": "Studio"]),
                     GraphicControl.show(banner, values: ["headline": "On air", "subhead": "Later"])].compactMap { $0 }
        for c in commands {
            XCTAssertEqual(catalog.problems(command: c.name, payload: c.payload, role: .admin), [], "\(c.name) \(c.payload)")
        }
    }
}
