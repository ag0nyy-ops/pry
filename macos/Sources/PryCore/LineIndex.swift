// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// Sparse line index over memory-mapped bytes: keeps the start of every
/// `stride`-th row, so a 4 GB file with tens of millions of lines stays small.
/// A row lookup scans forward at most `stride - 1` rows. A row is a line, or the
/// next piece of a line longer than `maxLineBytes`, so nothing is hidden.
public final class LineIndex: @unchecked Sendable {
    public static let stride = 64
    public static let maxLineBytes = 16_384

    private let data: Data
    private let bom: Int                      // bytes of byte order mark
    private let unit: Int                     // 2 for UTF-16
    private let bigEndian: Bool
    private var anchors: [Int] = [0]          // byte offset of row k * stride
    private var lines = 0                     // rows indexed so far
    private var scanned = 0                   // bytes scanned so far
    private let lock = NSLock()

    public init(data: Data) {
        self.data = data
        let head = [UInt8](data.prefix(3))
        if head.starts(with: [0xFF, 0xFE]) { (bom, unit, bigEndian) = (2, 2, false) }
        else if head.starts(with: [0xFE, 0xFF]) { (bom, unit, bigEndian) = (2, 2, true) }
        else { (bom, unit, bigEndian) = (head == [0xEF, 0xBB, 0xBF] ? 3 : 0, 1, false) }
    }

    public var lineCount: Int { lock.lock(); defer { lock.unlock() }; return lines }
    public var isComplete: Bool { lock.lock(); defer { lock.unlock() }; return scanned >= data.count }

    /// A piece of another index's bytes, starting on a row.
    private init(piece: Data, bom: Int, unit: Int, bigEndian: Bool) {
        (data, self.bom, self.unit, self.bigEndian) = (piece, bom, unit, bigEndian)
    }

    /// Rows `block * stride` onward, read from the file rather than the mapping:
    /// reading a mapping past where another program has since cut the file kills the app.
    /// Nil if the file no longer reaches that far.
    private func piece(_ block: Int, from file: FileHandle) -> LineIndex? {
        lock.lock()
        let start = anchors[block], end = block + 1 < anchors.count ? anchors[block + 1] : scanned
        lock.unlock()
        var bytes = Data()
        if end > start {
            guard (try? file.seek(toOffset: UInt64(start))) != nil,
                  let read = try? file.read(upToCount: end - start), read.count == end - start else { return nil }
            bytes = read
        }
        let part = LineIndex(piece: bytes, bom: block == 0 ? bom : 0, unit: unit, bigEndian: bigEndian)
        while part.scan() {}
        return part
    }

    /// Where the row after the one starting at `p` begins.
    private func next(_ base: UnsafeRawPointer, _ p: Int) -> Int {
        let size = data.count, limit = min(size, p + Self.maxLineBytes + unit)
        func byte(_ i: Int) -> UInt8 { base.load(fromByteOffset: i, as: UInt8.self) }
        var q = p
        while q < limit, let hit = memchr(base + q, 0x0A, limit - q) {
            let at = base.distance(to: hit)
            if unit == 1 { return at + 1 }
            if bigEndian { if at % 2 == 1, byte(at - 1) == 0 { return at + 1 } }
            else if at % 2 == 0, at + 1 < size, byte(at + 1) == 0 { return at + 2 }
            q = at + 1
        }
        guard size - p > Self.maxLineBytes else { return size }
        var e = p + Self.maxLineBytes
        if unit == 1 {
            // Not inside a UTF-8 character.
            var k = 0
            while k < 3, byte(e) & 0xC0 == 0x80 { e -= 1; k += 1 }
        } else if (0xDC...0xDF).contains(byte(bigEndian ? e : e + 1 < size ? e + 1 : e)) {
            e -= 2                                   // nor between a surrogate pair
        }
        return e
    }

    /// Scans the next `chunk` bytes. Call repeatedly off the main thread until it returns false.
    public func scan(chunk: Int = 8 << 20) -> Bool {
        lock.lock(); let start = scanned; var count = lines; lock.unlock()
        let end = min(data.count, start + chunk)
        guard start < end else { return false }
        var newAnchors: [Int] = []
        var p = start
        data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) in
            let base = raw.baseAddress!
            while p < end {
                p = next(base, p)
                count += 1
                if count % Self.stride == 0 { newAnchors.append(p) }
            }
        }
        lock.lock()
        anchors.append(contentsOf: newAnchors)
        scanned = p
        lines = count
        lock.unlock()
        return p < data.count
    }

    /// Where row `i` starts and where the next one does.
    private func row(_ i: Int) -> (start: Int, next: Int)? {
        lock.lock()
        guard i < lines else { lock.unlock(); return nil }
        var p = anchors[i / Self.stride]
        lock.unlock()
        return data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) -> (Int, Int) in
            let base = raw.baseAddress!
            for _ in 0..<(i % Self.stride) { p = next(base, p) }
            return (p, next(base, p))
        }
    }

    private func byte(_ i: Int) -> UInt8 { data[data.startIndex + i] }

    /// Whether row `i` ends with a line break, rather than going on in the next row.
    public func endsLine(_ i: Int) -> Bool {
        guard let r = row(i), r.next - r.start >= unit else { return false }
        if unit == 1 { return byte(r.next - 1) == 0x0A }
        return byte(r.next - (bigEndian ? 1 : 2)) == 0x0A && byte(r.next - (bigEndian ? 2 : 1)) == 0
    }

    /// Byte range of row `i`, without its line ending (UTF-16 keeps it until decoding).
    public func range(ofLine i: Int) -> Range<Int>? {
        guard let r = row(i) else { return nil }
        var e = r.next
        if unit == 1 {
            if e > r.start && byte(e - 1) == 0x0A { e -= 1 }
            if e > r.start && byte(e - 1) == 0x0D { e -= 1 }
        }
        return r.start..<e
    }

    /// Row `i` as the text view shows it: tabs expanded to the next multiple of 8.
    public func shown(_ i: Int) -> String {
        let s = line(i)
        guard s.utf8.contains(9) else { return s }
        var out = "", column = 0
        for c in s {
            if c == "\t" {
                let n = 8 - column % 8
                out += String(repeating: " ", count: n)
                column += n
            } else {
                out.append(c)
                column += 1
            }
        }
        return out
    }

    /// Every case-insensitive hit of `query` in `s`, as UTF-16 ranges.
    public static func matches(of query: String, in s: String) -> [NSRange] {
        let text = s as NSString
        var found: [NSRange] = [], from = 0
        while from < text.length {
            let r = text.range(of: query, options: .caseInsensitive, range: NSRange(location: from, length: text.length - from))
            guard r.location != NSNotFound, r.length > 0 else { break }
            found.append(r)
            from = r.location + r.length
        }
        return found
    }

    public struct Match: Equatable, Sendable {
        public let row: Int
        public let range: NSRange   // in `shown(row)`
        public init(row: Int, range: NSRange) { (self.row, self.range) = (row, range) }
    }

    /// The next hit after (or before) `column` on `row`, wrapping round the file.
    /// Only rows indexed so far are searched. `cancelled` is asked now and then.
    /// With `url`, the file is read instead of the mapping, and a file cut short ends the search.
    // ponytail: decodes row by row, and misses a hit split across two pieces of a
    // line over `maxLineBytes`. A byte search if either matters.
    public func find(_ query: String, row: Int, column: Int, backward: Bool, reading url: URL? = nil,
                     cancelled: () -> Bool = { false }) -> Match? {
        let n = lineCount
        guard n > 0, !query.isEmpty else { return nil }
        let first = min(max(0, row), n - 1)
        let file = url.flatMap { try? FileHandle(forReadingFrom: $0) }
        if url != nil && file == nil { return nil }
        defer { try? file?.close() }
        var part: (block: Int, rows: LineIndex)?
        for step in 0...n {
            if step % 1024 == 0, cancelled() { return nil }
            let i = ((first + (backward ? -step : step)) % n + n) % n
            let text: String
            if let file {
                if part?.block != i / Self.stride {
                    guard let rows = piece(i / Self.stride, from: file) else { return nil }
                    part = (i / Self.stride, rows)
                }
                text = part!.rows.shown(i % Self.stride)
            } else {
                text = shown(i)
            }
            var hits = Self.matches(of: query, in: text)
            if step == 0 { hits = hits.filter { backward ? $0.location < column : $0.location > column } }
            if let hit = backward ? hits.last : hits.first { return Match(row: i, range: hit) }
        }
        return nil
    }

    public func line(_ i: Int) -> String {
        guard let r = range(ofLine: i) else { return "" }
        let start = i == 0 ? min(bom, r.upperBound) : r.lowerBound
        let bytes = data[data.startIndex + start ..< data.startIndex + r.upperBound]
        if unit == 2 {
            var s = String(data: bytes, encoding: bigEndian ? .utf16BigEndian : .utf16LittleEndian) ?? ""
            while let last = s.last, last.isNewline { s.removeLast() }
            return s
        }
        return String(data: bytes, encoding: .utf8) ?? String(data: bytes, encoding: .windowsCP1252) ?? String(data: bytes, encoding: .isoLatin1) ?? ""
    }
}

/// Hex dump rows, 16 bytes each.
public enum Hex {
    public static let bytesPerRow = 16
    private static let digits = Array("0123456789abcdef")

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
            hex.append(digits[Int(b >> 4)])   // String(format:) per byte is slow enough to feel
            hex.append(digits[Int(b & 15)])
            hex.append(" ")
            if (k + 1) % 8 == 0 && k + 1 < width { hex += " " }
            ascii.append(b >= 0x20 && b < 0x7F ? Character(UnicodeScalar(b)) : ".")
        }
        // Gaps a full row has that this one didn't reach.
        let groupGaps = (width - 1) / 8 - min(bytes.count / 8, (width - 1) / 8)
        let pad = String(repeating: " ", count: (width - bytes.count) * 3 + groupGaps)
        return String(format: "%010llx  ", UInt64(start)) + hex + pad + " " + ascii
    }
}
