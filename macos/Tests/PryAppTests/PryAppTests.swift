// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import XCTest
import PryCore
import PryShared
@testable import pry

private final class FakeMedia: NSView, MediaPlayer {
    var savingClip = false
    var locked = false, stopped = false
    static func warmUp() {}
    static func make(url: URL, audio: Bool, host: MediaHost) -> NSView { FakeMedia() }
    func togglePlay() {}
    func jump(_ seconds: Int32) {}
    func volume(_ delta: Int32) {}
    func setRate(_ rate: Float) {}
    func markIn() {}
    func markOut() {}
    func saveClip() {}
    func cancelClip() { savingClip = false }
    func lockForLeaving() { locked = true }
    func stop() { stopped = true }
}

final class PryAppTests: XCTestCase {
    private var dir: URL!
    private static let window: Void = { _ = NSApplication.shared; Viewer.shared.makeWindow() }()

    override func setUpWithError() throws {
        _ = Self.window
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws {
        Ask.answer = { $0.runModal() }
        try FileManager.default.removeItem(at: dir)
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    func testNoClipCanStartWhileAnotherFileLoads() throws {
        let next = dir.appendingPathComponent("next.txt")
        try Data("x".utf8).write(to: next)
        let media = FakeMedia()
        Viewer.shared.show(media)
        Viewer.shared.open(next)
        XCTAssertTrue(media.locked)
        spin(0.5)
    }

    func testAPlaybackErrorWaitsForTheClip() {
        let media = FakeMedia()
        media.savingClip = true
        Viewer.shared.show(media)
        Viewer.shared.playbackFailed(dir.appendingPathComponent("a.mp4"))
        XCTAssertFalse(media.stopped)
        media.savingClip = false
        spin(1)
        XCTAssertTrue(media.stopped)
    }

    func testASecondRequestDoesNotStackAnotherPrompt() throws {
        let f = dir.appendingPathComponent("a.txt")
        try Data("a".utf8).write(to: f)
        let editor = EditorView(url: f, contents: "a", encoding: .utf8, disk: Data("a".utf8), zoom: 1)
        Viewer.shared.show(editor)
        editor.textDidChange(Notification(name: NSText.didChangeNotification))
        var asked = 0
        Ask.answer = { _ in
            asked += 1
            if asked == 1 { XCTAssertFalse(Viewer.shared.confirmLeave()) }
            return .alertThirdButtonReturn   // Don't Save
        }
        XCTAssertTrue(Viewer.shared.confirmLeave())
        XCTAssertEqual(asked, 1)
        XCTAssertFalse(Ask.isUp)
    }

    func testPDFHitsAreCapped() throws {
        let url = dir.appendingPathComponent("a.pdf")
        var box = CGRect(x: 0, y: 0, width: 612, height: 792)
        let pdf = try XCTUnwrap(CGContext(url as CFURL, mediaBox: &box, nil))
        for _ in 0..<5 {
            pdf.beginPDFPage(nil)
            NSGraphicsContext.current = NSGraphicsContext(cgContext: pdf, flipped: false)
            for i in 0..<40 {
                (String(repeating: "a ", count: 20) as NSString).draw(at: NSPoint(x: 20, y: 20 + i * 18),
                    withAttributes: [.font: NSFont.systemFont(ofSize: 12)])
            }
            pdf.endPDFPage()
        }
        pdf.closePDF()
        NSGraphicsContext.current = nil
        let viewer = try XCTUnwrap(PDFViewer(url: url))   // 4,000 hits
        viewer.search("a")
        spin(3)
        XCTAssertEqual(viewer.hits.count, PDFViewer.maxHits)
    }
}
