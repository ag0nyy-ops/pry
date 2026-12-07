// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import XCTest
@testable import PryCore
import PryShared

final class DetectTests: XCTestCase {
    func bytes(_ s: String, pad: Int = 0) -> [UInt8] { Array(s.utf8) + [UInt8](repeating: 0, count: pad) }

    func testMagicBeatsExtension() {
        let mkv: [UInt8] = [0x1A, 0x45, 0xDF, 0xA3] + [UInt8](repeating: 0, count: 60)
        XCTAssertEqual(Detect.kind(header: mkv, ext: "txt"), .video)
        XCTAssertEqual(Detect.kind(header: mkv, ext: "mka"), .audio)
        XCTAssertEqual(Detect.kind(header: bytes("OggS", pad: 60) + bytes("\u{01}vorbis"), ext: "bin"), .audio)
        XCTAssertEqual(Detect.kind(header: bytes("OggS", pad: 24) + [0x80] + bytes("theora"), ext: "ogg"), .video)
        XCTAssertEqual(Detect.kind(header: bytes("RIFF\0\0\0\0AVI LIST"), ext: "jpg"), .video)
        XCTAssertEqual(Detect.kind(header: bytes("MAC ", pad: 40), ext: ""), .audio)
        XCTAssertEqual(Detect.kind(header: bytes("wvpk", pad: 40), ext: "zip"), .audio)
    }

    func testTsIsDecidedByContent() {
        var ts = [UInt8](repeating: 0xFF, count: 188 * 4)
        for i in 0..<4 { ts[i * 188] = 0x47 }
        XCTAssertEqual(Detect.kind(header: ts, ext: "ts"), .video)
        XCTAssertEqual(Detect.kind(header: bytes("const x: number = 1;\n"), ext: "ts"), .text)
        var m2ts = [UInt8](repeating: 0xFF, count: 192 * 4)
        for i in 0..<4 { m2ts[4 + i * 192] = 0x47 }
        XCTAssertEqual(Detect.kind(header: m2ts, ext: "m2ts"), .video)
    }

    func testModAtOffset1080() {
        var mod = [UInt8](repeating: 0, count: 1084)
        mod.replaceSubrange(1080..<1084, with: Array("M.K.".utf8))
        XCTAssertEqual(Detect.kind(header: mod, ext: "dat"), .audio)
    }

    func testTextAndBinaryFallback() {
        XCTAssertEqual(Detect.kind(header: bytes("hello\nworld\n"), ext: "xyz"), .text)
        XCTAssertEqual(Detect.kind(header: Array("café\n".utf8), ext: ""), .text)
        XCTAssertEqual(Detect.kind(header: [0x00, 0x01, 0x02, 0xFF, 0x10], ext: "xyz"), .binary)
        XCTAssertEqual(Detect.kind(header: [0x00, 0x01, 0x02, 0xFF, 0x10], ext: "ape"), .audio)  // weak magic: extension
        XCTAssertEqual(Detect.kind(header: [], ext: ""), .text)
    }

    /// Runs detection over generated samples (scripts/make-samples.sh) when present.
    func testSampleFiles() throws {
        let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../Samples").standardized
        guard let files = try? FileManager.default.contentsOfDirectory(atPath: dir.path), !files.isEmpty else {
            throw XCTSkip("no Samples folder; run scripts/make-samples.sh")
        }
        let audio: Set = ["ogg", "oga", "opus", "spx", "mka", "weba", "wma", "wv", "tta", "ac3", "eac3", "dts",
                          "amr", "ra", "voc", "mp3", "flac", "wav", "ape", "tak", "mpc", "dsf", "dff", "shn",
                          "mod", "xm", "s3m", "it", "dtshd"]
        let expected: [String: Kind] = ["typescript.ts": .text, "wrong-extension.txt": .video,
                                        "unknown.bin": .binary, "notes.xyz": .text]
        let text: Set = ["srt", "idx", "ass", "ssa", "vtt"]
        for f in files where !f.hasPrefix(".") {
            let url = dir.appendingPathComponent(f)
            let h = try [UInt8](FileHandle(forReadingFrom: url).read(upToCount: Detect.headerSize) ?? Data())
            let ext = url.pathExtension.lowercased()
            let want = expected[f] ?? (text.contains(ext) ? .text : audio.contains(ext) ? .audio : .video)
            XCTAssertEqual(Detect.kind(header: h, ext: ext), want, f)
        }
    }
}

final class PeaksTests: XCTestCase {
    func testBucketsAndColumns() {
        var p = Peaks()
        p.feed((0..<(Peaks.bucketSamples * 3 + 5)).map { Float($0 % 2 == 0 ? 1 : -1) * Float($0) / 1000 })
        p.finish()
        XCTAssertEqual(p.count, 4)
        let cols = p.columns(8, totalBuckets: 8)   // only half decoded
        XCTAssertNotNil(cols[3])
        XCTAssertNil(cols[4])
        let c = cols[0]!
        XCTAssertLessThan(c.0, 0); XCTAssertGreaterThan(c.1, 0)
    }

    func testCacheKeyStableAndDistinct() {
        let a = Peaks.cacheKey(path: "/a.ogg", size: 10, mtime: 1)
        XCTAssertEqual(a, Peaks.cacheKey(path: "/a.ogg", size: 10, mtime: 1))
        XCTAssertNotEqual(a, Peaks.cacheKey(path: "/a.ogg", size: 11, mtime: 1))
        XCTAssertNotEqual(a, Peaks.cacheKey(path: "/a.ogg", size: 10, mtime: 2))
    }
}

final class LineIndexTests: XCTestCase {
    func testLinesAcrossChunksAndStride() {
        let text = (0..<1000).map { "line \($0)" }.joined(separator: "\r\n")   // no trailing newline
        let idx = LineIndex(data: Data(text.utf8))
        while idx.scan(chunk: 777) {}
        XCTAssertEqual(idx.lineCount, 1000)
        for i in [0, 1, 63, 64, 65, 500, 999] { XCTAssertEqual(idx.line(i), "line \(i)") }
        XCTAssertEqual(idx.line(1000), "")
    }

    func testTrailingNewlineAndLatin1() {
        var d = Data("a\n".utf8); d.append(contentsOf: [0x63, 0x61, 0x66, 0xE9, 0x0A])   // "café" in CP1252
        let idx = LineIndex(data: d)
        while idx.scan() {}
        XCTAssertEqual(idx.lineCount, 2)
        XCTAssertEqual(idx.line(1), "café")
    }

    func testHexRow() {
        let d = Data("Hello, pry!".utf8)
        XCTAssertEqual(Hex.rowCount(d.count), 1)
        XCTAssertTrue(Hex.row(0, in: d).hasPrefix("0000000000  48 65 6c 6c 6f 2c 20 70  72 79 21"))
        XCTAssertTrue(Hex.row(0, in: d).hasSuffix("Hello, pry!"))
    }

    func testHexWidths() {
        let d = Data((0..<40).map { UInt8($0 + 0x41) })
        XCTAssertEqual(Hex.rowCount(d.count, width: 8), 5)
        XCTAssertEqual(Hex.rowCount(d.count, width: 32), 2)
        for w in QuickActions.hexWidths {
            // Every full row has the same length, and the ASCII column starts at the same place in a short row.
            XCTAssertEqual(Hex.row(0, in: d, width: w).count, Hex.rowLength(width: w))
            let last = Hex.row(Hex.rowCount(d.count, width: w) - 1, in: d, width: w)
            let asciiStart = Hex.rowLength(width: w) - w
            XCTAssertEqual(last.dropFirst(asciiStart - 1).first, " ")
        }
        XCTAssertTrue(Hex.row(1, in: d, width: 8).hasPrefix("0000000008  49 4a 4b 4c 4d 4e 4f 50  IJKLMNOP"))
        XCTAssertTrue(Hex.row(0, in: d, width: 32).contains("48  49"))   // gap after every 8 bytes
        XCTAssertEqual(Hex.row(0, in: d, width: 16), Hex.row(0, in: d))
    }
}

final class QuickActionsTests: XCTestCase {
    func testDefaultsAreNeutral() {
        let q = QuickActions()
        XCTAssertEqual(q.speedValue, 1)
        XCTAssertEqual(q.zoomValue, 1)
        XCTAssertEqual(q.hexWidth, 16)
        XCTAssertFalse(q.looping)
        XCTAssertTrue(QuickActions.hexWidths.contains(QuickActions.hexWidthDefault))
    }

    func testSpeedStepsStopAtHalfAndDouble() {
        var q = QuickActions()
        XCTAssertTrue(q.stepSpeed(-1))
        XCTAssertEqual(q.speedValue, 0.75)
        XCTAssertTrue(q.stepSpeed(-1))
        XCTAssertFalse(q.stepSpeed(-1))
        XCTAssertFalse(q.canSlowDown)
        XCTAssertEqual(q.speedValue, 0.5)
        for _ in 0..<20 { q.stepSpeed(1) }
        XCTAssertEqual(q.speedValue, 2)
        XCTAssertFalse(q.canSpeedUp)
        XCTAssertTrue(q.resetSpeed())
        XCTAssertFalse(q.resetSpeed())
        XCTAssertEqual(q.speedValue, 1)
    }

    func testZoomStepsAndResets() {
        var q = QuickActions()
        XCTAssertTrue(q.stepZoom(1))
        XCTAssertEqual(QuickActions.zoomLabel(q.zoomValue), "110%")
        for _ in 0..<20 { q.stepZoom(-1) }
        XCTAssertEqual(QuickActions.zoomLabel(q.zoomValue), "70%")
        XCTAssertFalse(q.canZoomOut)
        XCTAssertTrue(q.resetZoom())
        XCTAssertEqual(QuickActions.zoomLabel(q.zoomValue), "100%")
    }

    func testLabels() {
        XCTAssertEqual(QuickActions.speedLabel(1), "1x")
        XCTAssertEqual(QuickActions.speedLabel(0.75), "0.75x")
        XCTAssertEqual(QuickActions.speedLabel(1.5), "1.5x")
        XCTAssertEqual(QuickActions.speedLabel(2), "2x")
        XCTAssertEqual(QuickActions.zoomLabel(1.25), "125%")
    }

    func testHexTopKeepsTheSameByte() {
        // Row 10 at 16 bytes starts at byte 160: row 20 at 8, row 5 at 32.
        XCTAssertEqual(QuickActions.hexTop(10, from: 16, to: 8), 20)
        XCTAssertEqual(QuickActions.hexTop(10, from: 16, to: 32), 5)
    }
}
