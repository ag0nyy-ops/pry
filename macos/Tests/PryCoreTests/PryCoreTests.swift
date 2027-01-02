// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import PDFKit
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

    func testLongLinesGoOnInTheNextRow() {
        let long = "a" + String(repeating: "é", count: 20_000)
        let idx = LineIndex(data: Data((long + "\nlast\n").utf8))
        while idx.scan(chunk: 100) {}
        var joined = ""
        for i in 0..<idx.lineCount {
            joined += idx.line(i)
            if idx.endsLine(i) { joined += "\n" }
        }
        XCTAssertEqual(joined, long + "\nlast\n")
        XCTAssertEqual(idx.lineCount, 4)   // 40,001 bytes in three rows, then "last"
    }

    func testUTF16Lines() {
        for (bom, encoding) in [([0xFF, 0xFE] as [UInt8], String.Encoding.utf16LittleEndian), ([0xFE, 0xFF], .utf16BigEndian)] {
            let body = "one\r\n\u{0A0A} two\nthree"
            let idx = LineIndex(data: Data(bom) + body.data(using: encoding)!)
            while idx.scan() {}
            XCTAssertEqual(idx.lineCount, 3)
            XCTAssertEqual((0..<3).map { idx.line($0) }, ["one", "\u{0A0A} two", "three"])
        }
    }

    func testVeryLongLineIsFound() {
        XCTAssertFalse(TextFile.hasLine(over: 4, in: Data("abcd\nabcd\n".utf8)))
        XCTAssertTrue(TextFile.hasLine(over: 4, in: Data("ab\nabcde".utf8)))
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

final class TextFileTests: XCTestCase {
    func testEveryEncodingRoundTrips() throws {
        let cases: [([UInt8], TextEncoding)] = [
            (Array("A=1\r\nB=2\n".utf8), .utf8),
            ([0xEF, 0xBB, 0xBF] + Array("hi\r\n".utf8), .utf8BOM),
            ([0xFF, 0xFE, 0x68, 0, 0x0D, 0, 0x0A, 0], .utf16LE),
            ([0xFE, 0xFF, 0, 0x68], .utf16BE),
            ([0x63, 0x61, 0x66, 0xE9, 0x20, 0x80, 0x81, 0x0A], .windows1252),
        ]
        for (bytes, encoding) in cases {
            let file = try XCTUnwrap(TextFile.decode(Data(bytes)), "\(encoding)")
            XCTAssertEqual(file.encoding, encoding)
            XCTAssertEqual(try TextFile.encode(file.text, file.encoding), Data(bytes))
        }
    }

    func testBinaryIsNotText() {
        XCTAssertNil(TextFile.decode(Data([0x7F, 0x45, 0x4C, 0x46, 0, 0, 0xFF])))
        XCTAssertNil(TextFile.decode(Data(Array("ok".utf8) + [0] + Array("nul".utf8))))
    }

    func testNewline() {
        XCTAssertEqual(TextFile.newline(of: "a\r\nb\r\n"), "\r\n")
        XCTAssertEqual(TextFile.newline(of: "a\nb\n"), "\n")
    }

    func testSaveKeepsPermissionsAndFollowsSymlinks() throws {
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }
        let env = dir.appendingPathComponent(".env"), link = dir.appendingPathComponent("link.env")
        try Data("A=1\n".utf8).write(to: env)
        try fm.setAttributes([.posixPermissions: 0o600], ofItemAtPath: env.path)
        try fm.createSymbolicLink(at: link, withDestinationURL: env)
        try TextFile.save("A=2\n", .utf8, to: link)
        XCTAssertEqual(try String(contentsOf: env, encoding: .utf8), "A=2\n")
        XCTAssertEqual(try fm.attributesOfItem(atPath: env.path)[.posixPermissions] as? Int, 0o600)
        XCTAssertEqual(try fm.destinationOfSymbolicLink(atPath: link.path), env.path)
        XCTAssertEqual(try fm.contentsOfDirectory(atPath: dir.path).sorted(), [".env", "link.env"])
    }

    private func scratch() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    func testAnotherProgramsChangeIsNoticed() throws {
        let dir = try scratch()
        defer { try? FileManager.default.removeItem(at: dir) }
        let f = dir.appendingPathComponent(".env")
        let written = try TextFile.save("A=1\n", .utf8, to: f)
        XCTAssertFalse(TextFile.changed(f, since: written))
        try Data("A=2\n".utf8).write(to: f)
        XCTAssertTrue(TextFile.changed(f, since: written))
        try FileManager.default.removeItem(at: f)
        XCTAssertTrue(TextFile.changed(f, since: written))
        // Created again, it is private: it may hold secrets.
        try TextFile.save("A=3\n", .utf8, to: f)
        XCTAssertEqual(try FileManager.default.attributesOfItem(atPath: f.path)[.posixPermissions] as? Int, 0o600)
    }

    func testReadOnlyFileIsLeftAlone() throws {
        let fm = FileManager.default
        let dir = try scratch()
        defer { try? fm.removeItem(at: dir) }
        let f = dir.appendingPathComponent("locked.txt")
        try Data("keep\n".utf8).write(to: f)
        try fm.setAttributes([.posixPermissions: 0o444], ofItemAtPath: f.path)
        XCTAssertThrowsError(try TextFile.save("lost\n", .utf8, to: f))
        XCTAssertEqual(try String(contentsOf: f, encoding: .utf8), "keep\n")
        XCTAssertEqual(try fm.contentsOfDirectory(atPath: dir.path), ["locked.txt"])
    }

    func testSizeIsTheTargetsThroughASymlink() throws {
        let fm = FileManager.default
        let dir = try scratch()
        defer { try? fm.removeItem(at: dir) }
        let f = dir.appendingPathComponent("big.log"), link = dir.appendingPathComponent("latest.log")
        try Data(count: 100_000).write(to: f)
        try fm.createSymbolicLink(at: link, withDestinationURL: f)
        XCTAssertEqual(TextFile.size(of: link), 100_000)
        XCTAssertEqual(TextFile.size(of: dir.appendingPathComponent("missing")), Int.max)
    }

    func testLineNumberAndIndent() {
        let s = "😀\r\nb\n    key: v" as NSString
        XCTAssertEqual(TextFile.lineNumber(in: s, at: 0), 1)
        XCTAssertEqual(TextFile.lineNumber(in: s, at: 4), 2)
        XCTAssertEqual(TextFile.lineNumber(in: s, at: s.length + 50), 3)
        XCTAssertEqual(TextFile.indent(in: s, at: 6), "")
        XCTAssertEqual(TextFile.indent(in: s, at: 8), "  ")
        XCTAssertEqual(TextFile.indent(in: s, at: s.length), "    ")
    }

    func testPicturesInAnMP4BoxAreNotVideo() {
        let heic: [UInt8] = [0, 0, 0, 24] + Array("ftypheic".utf8) + [0, 0, 0, 0]
        XCTAssertEqual(Detect.kind(header: heic, ext: "heic"), .binary)
        let mp4: [UInt8] = [0, 0, 0, 24] + Array("ftypisom".utf8) + [0, 0, 0, 0]
        XCTAssertEqual(Detect.kind(header: mp4, ext: "mp4"), .video)
        XCTAssertEqual(Detect.kind(header: Array("%PDF-1.7\n1 0 obj\n".utf8), ext: "pdf"), .binary)
    }

    func testHighlightFindsKeysAndComments() {
        let env = Highlight.forFile(".env")!.spans("# note\nAPI_KEY=abc\n")
        XCTAssertEqual(env.first?.shade, .comment)
        XCTAssertTrue(env.contains { $0.shade == .key && $0.range.length == 7 })
        XCTAssertTrue(Highlight.forFile("main.swift")!.spans("let x = 1 // hi").contains { $0.shade == .comment })
        XCTAssertNil(Highlight.forFile("notes.xyz"))
    }

    func testSourceFilesThatLookLikeMediaAreText() {
        XCTAssertEqual(Detect.kind(header: Array("ID3 parser notes\n".utf8), ext: "md"), .text)
        XCTAssertEqual(Detect.kind(header: [0xFF, 0xFE, 0x68, 0x00], ext: "txt"), .text)
    }
}

final class ClipTests: XCTestCase {
    func testMarksStayInOrder() {
        var m = ClipMarks()
        XCTAssertNil(m.range(duration: 60))
        m.setEnd(10)
        XCTAssertEqual(m.range(duration: 60)?.end, 10)
        m.setStart(20)
        XCTAssertNil(m.end)
        m.setEnd(5)
        XCTAssertNil(m.start)
    }

    func testClipIsACopyThatNeverOverwrites() throws {
        let a = Clip.arguments(input: URL(fileURLWithPath: "/v/a.mkv"), output: URL(fileURLWithPath: "/v/o.mkv"), start: 5, length: 2.5, exact: false)
        XCTAssertTrue(a.contains("-n"))
        XCTAssertTrue(a.contains("copy"))
        XCTAssertLessThan(try XCTUnwrap(a.firstIndex(of: "-ss")), try XCTUnwrap(a.firstIndex(of: "-i")))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try Data().write(to: dir.appendingPathComponent("a clip.mkv"))
        XCTAssertEqual(Clip.unusedURL(in: dir, stem: "a clip", ext: "mkv").lastPathComponent, "a clip (1).mkv")
        XCTAssertEqual(Clip.stamp(61.25), "1:01.2")
        XCTAssertEqual(Clip.stem(for: URL(fileURLWithPath: "/v/a.mkv")), "a clip")
        XCTAssertLessThanOrEqual(Clip.stem(for: URL(fileURLWithPath: "/v/\(String(repeating: "漢", count: 80)).mkv")).utf8.count, 185)
    }
}

final class FindTests: XCTestCase {
    private func index(_ data: Data) -> LineIndex {
        let i = LineIndex(data: data)
        while i.scan() {}
        return i
    }

    func testStepsThroughEveryHitBothWaysAndWraps() {
        let i = index(Data("one Two two\n\nthree\n\ttwo\n".utf8))
        func hit(_ row: Int, _ column: Int, back: Bool = false) -> [Int]? {
            i.find("two", row: row, column: column, backward: back).map { [$0.row, $0.range.location] }
        }
        XCTAssertEqual(hit(0, -1), [0, 4])
        XCTAssertEqual(hit(0, 4), [0, 8])
        XCTAssertEqual(hit(0, 8), [3, 8])          // the tab counts as eight columns
        XCTAssertEqual(hit(3, 8), [0, 4])          // round to the top
        XCTAssertEqual(hit(0, 4, back: true), [3, 8])
        XCTAssertEqual(hit(3, 8, back: true), [0, 8])
        XCTAssertNil(i.find("four", row: 0, column: -1, backward: false))
        XCTAssertNil(i.find("", row: 0, column: -1, backward: false))
        XCTAssertNil(i.find("two", row: 0, column: -1, backward: false) { true })
    }

    func testOnlyHitComesBackAndUTF16IsSearched() {
        let i = index(Data("a\nneedle\nb".utf8))
        XCTAssertEqual(i.find("needle", row: 1, column: 0, backward: false)?.row, 1)
        let wide = index(Data([0xFF, 0xFE]) + "x\r\nCAFÉ\r\n".data(using: .utf16LittleEndian)!)
        XCTAssertEqual(wide.find("café", row: 0, column: -1, backward: false),
                       LineIndex.Match(row: 1, range: NSRange(location: 0, length: 4)))
    }
}

final class SpeedPathTests: XCTestCase {
    func testLineLimitEdges() {
        func over(_ s: String) -> Bool { TextFile.hasLine(over: 4, in: Data(s.utf8)) }
        XCTAssertFalse(over(""))
        XCTAssertFalse(over("abcd"))
        XCTAssertTrue(over("abcde"))
        XCTAssertTrue(over("abcde\n"))
        XCTAssertFalse(over("\n\n\n\n\n\n"))
        XCTAssertFalse(over("abcd\nabcd"))
        XCTAssertTrue(over("abcd\nabcde"))
        XCTAssertEqual(TextFile.newline(of: "\na\r\n"), "\n")
        XCTAssertEqual(TextFile.newline(of: ""), "\n")
    }

    func testNeighborIsInFinderOrderAndSkipsFolders() throws {
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try fm.createDirectory(at: dir.appendingPathComponent("f3"), withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }
        for n in ["f10", "f2", "f1", ".hidden"] { try Data().write(to: dir.appendingPathComponent(n)) }
        func step(_ from: String, _ d: Int) -> String? { TextFile.neighbor(of: dir.appendingPathComponent(from), d)?.lastPathComponent }
        XCTAssertEqual(step("f1", 1), "f2")
        XCTAssertEqual(step("f2", 1), "f10")     // 2 before 10, and the folder f3 is not a file
        XCTAssertEqual(step("f10", -1), "f2")
        XCTAssertNil(step("f10", 1))
        XCTAssertNil(step("f1", -1))
    }
}

final class LostWorkTests: XCTestCase {
    func testALongFileNameCanBeSaved() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let f = dir.appendingPathComponent(String(repeating: "n", count: 251) + ".txt")   // 255 bytes
        try Data("old".utf8).write(to: f)
        try TextFile.save("new", .utf8, to: f)
        XCTAssertEqual(try String(contentsOf: f, encoding: .utf8), "new")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.path).count, 1)
    }

    func testShadingGivesUpRatherThanFreezing() {
        // Without a deadline each of these takes over 15 seconds.
        for (file, unit) in [("a.c", "/*a "), ("a.html", "<!--"), ("a.c", "\\\"")] {
            let start = Date()
            _ = Highlight.forFile(file)!.spans(String(repeating: unit, count: 40_000 / unit.utf8.count))
            XCTAssertLessThan(Date().timeIntervalSince(start), 5, unit)
        }
    }

    func testFormFieldsCannotBeTypedInto() throws {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 100 30] /P 3 0 R >>",
        ]
        var pdf = "%PDF-1.7\n"
        var offsets: [Int] = []
        for (i, o) in objects.enumerated() {
            offsets.append(pdf.utf8.count)
            pdf += "\(i + 1) 0 obj\n\(o)\nendobj\n"
        }
        let xref = pdf.utf8.count
        pdf += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for o in offsets { pdf += String(format: "%010d 00000 n \n", o) }
        pdf += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        let document = try XCTUnwrap(PDFDocument(data: Data(pdf.utf8)))
        let page = try XCTUnwrap(document.page(at: 0))
        XCTAssertEqual(page.annotations.map(\.isReadOnly), [false])
        PDFForms.lock(document)
        XCTAssertEqual(page.annotations.map(\.isReadOnly), [true])
    }
}

final class TruncatedFindTests: XCTestCase {
    private func scratch(_ data: Data) throws -> (url: URL, index: LineIndex) {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("pry-\(UUID().uuidString)")
        try data.write(to: url)
        let index = LineIndex(data: try Data(contentsOf: url, options: .alwaysMapped))
        while index.scan() {}
        return (url, index)
    }

    func testAFileCutShortDuringAFindDoesNotCrash() throws {
        let (url, index) = try scratch(Data(String(repeating: "line\n", count: 200_000).utf8))
        defer { try? FileManager.default.removeItem(at: url) }
        let hit = index.find("needle", row: 0, column: -1, backward: false, reading: url) {
            truncate(url.path, 0)   // after the search has started
            return false
        }
        XCTAssertNil(hit)
    }

    func testReadingTheFileFindsWhatTheMappingDoes() throws {
        let long = String(repeating: "é", count: 20_000) + " two"
        let text = String(repeating: "one\n", count: 130) + long + "\r\n\ttwo"
        for data in [Data(text.utf8), Data([0xEF, 0xBB, 0xBF]) + Data("two\n\(text)".utf8),
                     Data([0xFF, 0xFE]) + text.data(using: .utf16LittleEndian)!] {
            let (url, index) = try scratch(data)
            defer { try? FileManager.default.removeItem(at: url) }
            var row = 0, column = -1
            for _ in 0..<4 {
                let mapped = try XCTUnwrap(index.find("two", row: row, column: column, backward: false))
                XCTAssertEqual(index.find("two", row: row, column: column, backward: false, reading: url), mapped)
                (row, column) = (mapped.row, mapped.range.location)
            }
        }
    }
}
