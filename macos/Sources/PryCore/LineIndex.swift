// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// Sparse line index over memory-mapped bytes: keeps the start of every
/// `stride`-th line, so a 4 GB file with tens of millions of lines stays small.
/// A row lookup scans forward at most `stride - 1` lines.
public final class LineIndex: @unchecked Sendable {
    public static let stride = 64
    public static let maxLineBytes = 16_384   // ponytail: longer lines are cut for display

    private let data: Data
    private var anchors: [Int] = [0]          // byte offset of line k * stride
    private var lines = 0                     // lines indexed so far
    private var scanned = 0                   // bytes scanned so far
    private let lock = NSLock()

    public init(data: Data) { self.data = data }

    public var lineCount: Int { lock.lock(); defer { lock.unlock() }; return lines }
    public var isComplete: Bool { lock.lock(); defer { lock.unlock() }; return scanned >= data.count }

    /// Scans the next `chunk` bytes. Call repeatedly off the main thread until it returns false.
    public func scan(chunk: Int = 8 << 20) -> Bool {
        lock.lock(); let start = scanned; lock.unlock()
        let end = min(data.count, start + chunk)
        guard start < end else { return false }
        var newAnchors: [Int] = []
        var count = lineCount
        data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            let base = raw.baseAddress!
            var p = start
            while p < end, let hit = memchr(base + p, 0x0A, end - p) {
                p = base.distance(to: hit) + 1
                count += 1
                if count % Self.stride == 0 { newAnchors.append(p) }
            }
        }
        // A last line without a trailing newline still counts.
        let unterminated = end == data.count && data.last != 0x0A
        // Its start is already anchored when needed: an anchor is added right after every stride-th newline.
        lock.lock()
        anchors.append(contentsOf: newAnchors)
        scanned = end
        lines = count + (unterminated ? 1 : 0)
        lock.unlock()
        return end < data.count
    }

    /// Byte range of line `i`, without its line ending, capped at `maxLineBytes`.
    public func range(ofLine i: Int) -> Range<Int>? {
        lock.lock()
        guard i < lines else { lock.unlock(); return nil }
        var p = anchors[i / Self.stride]
        lock.unlock()
        return data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) -> Range<Int> in
            let base = raw.baseAddress!
            for _ in 0..<(i % Self.stride) {
                guard let hit = memchr(base + p, 0x0A, data.count - p) else { break }
                p = base.distance(to: hit) + 1
            }
            let searchEnd = min(data.count, p + Self.maxLineBytes)
            var e = searchEnd
            if let hit = memchr(base + p, 0x0A, searchEnd - p) { e = base.distance(to: hit) }
            if e > p && raw[e - 1] == 0x0D { e -= 1 }
            return p..<e
        }
    }

    public func line(_ i: Int) -> String {
        guard let r = range(ofLine: i) else { return "" }
        let bytes = data[data.startIndex + r.lowerBound ..< data.startIndex + r.upperBound]
        return String(data: bytes, encoding: .utf8) ?? String(data: bytes, encoding: .windowsCP1252) ?? ""
    }
}

/// Hex dump rows, 16 bytes each.
public enum Hex {
    public static let bytesPerRow = 16

    public static func rowCount(_ size: Int, width: Int = bytesPerRow) -> Int { (size + width - 1) / width }

    /// Characters in a full row: offset, hex bytes with an extra space every 8, ASCII.
    public static func rowLength(width: Int = bytesPerRow) -> Int { 10 + 2 + width * 3 + (width - 1) / 8 + 1 + width }

    public static func row(_ i: Int, in data: Data, width: Int = bytesPerRow) -> String {
        let start = i * width
        let end = min(data.count, start + width)
        guard start < end else { return "" }
        let bytes = data[data.startIndex + start ..< data.startIndex + end]
        var hex = "", ascii = ""
        for (k, b) in bytes.enumerated() {
            hex += String(format: "%02x ", b)
            if (k + 1) % 8 == 0 && k + 1 < width { hex += " " }
            ascii.append(b >= 0x20 && b < 0x7F ? Character(UnicodeScalar(b)) : ".")
        }
        // Gaps a full row has that this one didn't reach.
        let groupGaps = (width - 1) / 8 - min(bytes.count / 8, (width - 1) / 8)
        let pad = String(repeating: " ", count: (width - bytes.count) * 3 + groupGaps)
        return String(format: "%010llx  ", UInt64(start)) + hex + pad + " " + ascii
    }
}
