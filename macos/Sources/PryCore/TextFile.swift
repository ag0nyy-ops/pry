// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// A text file's encoding. A file is saved in the one it was opened in, with its
/// line endings left as they are. Nothing here logs or keeps file contents.
public enum TextEncoding: Equatable, Sendable {
    case utf8, utf8BOM, utf16LE, utf16BE, windows1252

    /// Shown in the editor's status line when it isn't plain UTF-8.
    public var label: String? {
        switch self {
        case .utf8: return nil
        case .utf8BOM: return "utf-8 bom"
        case .utf16LE: return "utf-16 le"
        case .utf16BE: return "utf-16 be"
        case .windows1252: return "windows-1252"
        }
    }

    var bom: [UInt8] {
        switch self {
        case .utf8, .windows1252: return []
        case .utf8BOM: return [0xEF, 0xBB, 0xBF]
        case .utf16LE: return [0xFF, 0xFE]
        case .utf16BE: return [0xFE, 0xFF]
        }
    }
}

public enum TextFile {
    /// Bigger files open in the read-only view.
    public static let maxEditBytes = 10 << 20

    public struct Unencodable: LocalizedError {
        public let character: String
        public var errorDescription: String? { "This file is Windows-1252, which has no “\(character)”. Remove it to save." }
    }

    /// Windows-1252's 0x80...0x9F. Unassigned bytes keep their own number, so every byte round-trips.
    private static let c1: [UInt32] = [
        0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0x8D, 0x17D, 0x8F,
        0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
    ]

    /// The text and its encoding, or nil for bytes that aren't text (those are never written).
    /// Anything returned here encodes back to exactly the same bytes.
    public static func decode(_ data: Data) -> (text: String, encoding: TextEncoding)? {
        let bytes = [UInt8](data)
        var candidates: [(String?, TextEncoding)] = []
        if bytes.starts(with: TextEncoding.utf8BOM.bom) {
            candidates = [(String(bytes: bytes.dropFirst(3), encoding: .utf8), .utf8BOM)]
        } else if bytes.starts(with: TextEncoding.utf16LE.bom) {
            candidates = [(String(bytes: bytes.dropFirst(2), encoding: .utf16LittleEndian), .utf16LE)]
        } else if bytes.starts(with: TextEncoding.utf16BE.bom) {
            candidates = [(String(bytes: bytes.dropFirst(2), encoding: .utf16BigEndian), .utf16BE)]
        } else if bytes.contains(0) {
            return nil
        } else if let s = String(bytes: bytes, encoding: .utf8) {
            candidates = [(s, .utf8)]
        } else {
            let control = bytes.filter { $0 < 0x20 && ![0x09, 0x0A, 0x0D, 0x0C, 0x1B].contains($0) }.count
            guard control * 1000 <= bytes.count else { return nil }
            var scalars = String.UnicodeScalarView()
            for b in bytes {
                let v = (0x80..<0xA0).contains(b) ? c1[Int(b) - 0x80] : UInt32(b)
                scalars.append(Unicode.Scalar(v)!)
            }
            candidates = [(String(scalars), .windows1252)]
        }
        for case let (text?, encoding) in candidates {
            if let back = try? encode(text, encoding), back == data, !text.unicodeScalars.contains("\0") {
                return (text, encoding)
            }
        }
        return nil
    }

    public static func encode(_ text: String, _ encoding: TextEncoding) throws -> Data {
        var out = Data(encoding.bom)
        switch encoding {
        case .utf8, .utf8BOM:
            out.append(contentsOf: text.utf8)
        case .utf16LE:
            for u in text.utf16 { out.append(UInt8(u & 0xFF)); out.append(UInt8(u >> 8)) }
        case .utf16BE:
            for u in text.utf16 { out.append(UInt8(u >> 8)); out.append(UInt8(u & 0xFF)) }
        case .windows1252:
            for s in text.unicodeScalars {
                if s.value < 0x80 || (0xA0...0xFF).contains(s.value) {
                    out.append(UInt8(s.value))
                } else if let i = c1.firstIndex(of: s.value) {
                    out.append(UInt8(0x80 + i))
                } else {
                    throw Unencodable(character: String(s))
                }
            }
        }
        return out
    }

    /// The line ending most lines use.
    public static func newline(of text: String) -> String {
        var crlf = 0, lf = 0
        var copy = text
        copy.withUTF8 { b in
            guard let base = b.baseAddress else { return }
            var p = 0
            while p < b.count, let hit = memchr(base + p, 0x0A, b.count - p) {
                let at = UnsafeRawPointer(base).distance(to: hit)
                lf += 1
                if at > 0, base[at - 1] == 0x0D { crlf += 1 }
                p = at + 1
            }
        }
        return crlf * 2 > lf ? "\r\n" : "\n"
    }

    /// A dotfile keeps its own name in front, so a leftover `.env.pry-1.tmp` still matches `.env*`.
    static func temporaryName(_ name: String) -> String {
        let dot = name.hasPrefix(".") ? "" : "."
        let end = ".pry-\(ProcessInfo.processInfo.processIdentifier).tmp"
        var short = name
        // A file name has 255 bytes: a long one must still be saveable.
        while short.utf8.count > 255 - dot.utf8.count - end.utf8.count { short.removeLast() }
        return dot + short + end
    }

    /// A file's bytes' size, through symlinks. An unknown size counts as too big to edit.
    public static func size(of url: URL) -> Int {
        (try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? Int.max
    }

    /// A longer line than this makes the editor's layout stall the app.
    public static let maxEditLine = 200_000

    public static func hasLine(over limit: Int, in data: Data) -> Bool {
        // memchr, not a byte loop: this runs on every text file opened.
        data.withUnsafeBytes { (b: UnsafeRawBufferPointer) in
            guard let base = b.baseAddress else { return false }
            var p = 0
            while b.count - p > limit {
                guard let hit = memchr(base + p, 0x0A, limit + 1) else { return true }
                p = base.distance(to: hit) + 1
            }
            return false
        }
    }

    /// The regular file `delta` (1 or -1) steps from `url` in its folder, in Finder order.
    /// One pass over the names, not a sort, and only candidates are stat'ed: big folders stay quick.
    public static func neighbor(of url: URL, _ delta: Int) -> URL? {
        func before(_ a: String, _ b: String) -> Bool {
            let r = a.localizedStandardCompare(b)
            return r == .orderedSame ? a < b : r == .orderedAscending
        }
        let files = (try? FileManager.default.contentsOfDirectory(
            at: url.deletingLastPathComponent(), includingPropertiesForKeys: [.isRegularFileKey], options: [.skipsHiddenFiles])) ?? []
        let current = url.lastPathComponent
        var best: (name: String, url: URL)?
        for f in files {
            let name = f.lastPathComponent
            guard name != current, delta > 0 ? before(current, name) : before(name, current) else { continue }
            if let best, delta > 0 ? !before(name, best.name) : !before(best.name, name) { continue }
            guard (try? f.resolvingSymlinksInPath().resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true else { continue }
            best = (name, f)
        }
        return best?.url
    }

    /// Whether what is on disk is no longer what was read or last written. A deleted file counts.
    public static func changed(_ url: URL, since loaded: Data) -> Bool {
        (try? Data(contentsOf: url.resolvingSymlinksInPath())) != loaded
    }

    /// The line `location` (in UTF-16 units) is on, counting from 1, without copying the text.
    public static func lineNumber(in s: NSString, at location: Int) -> Int {
        var line = 1, i = 0
        let end = min(location, s.length)
        var buf = [unichar](repeating: 0, count: 8192)
        while i < end {
            let n = min(buf.count, end - i)
            s.getCharacters(&buf, range: NSRange(location: i, length: n))
            for k in 0..<n where buf[k] == 0x0A { line += 1 }
            i += n
        }
        return line
    }

    /// The spaces and tabs before `location` on its line: what Enter repeats there.
    public static func indent(in s: NSString, at location: Int) -> String {
        let start = s.lineRange(for: NSRange(location: location, length: 0)).location
        let before = s.substring(with: NSRange(location: start, length: location - start))
        return String(before.prefix { $0 == " " || $0 == "\t" })
    }

    /// Writes a temp file next to the original, then swaps it in. The temp file is private
    /// from the start and takes the original's permissions; a file that has to be created
    /// again stays private. A read-only file is left alone. Returns the bytes written.
    @discardableResult
    public static func save(_ text: String, _ encoding: TextEncoding, to url: URL) throws -> Data {
        let data = try encode(text, encoding)
        let fm = FileManager.default
        let target = url.resolvingSymlinksInPath()   // save through a symlink, not over it
        let exists = fm.fileExists(atPath: target.path)
        if exists && !fm.isWritableFile(atPath: target.path) { throw CocoaError(.fileWriteNoPermission) }
        let tmp = target.deletingLastPathComponent().appendingPathComponent(temporaryName(target.lastPathComponent))
        try? fm.removeItem(at: tmp)   // left over from a crash
        let perms = (try? fm.attributesOfItem(atPath: target.path))?[.posixPermissions]
        guard fm.createFile(atPath: tmp.path, contents: nil, attributes: [.posixPermissions: 0o600]) else {
            throw CocoaError(.fileWriteNoPermission)
        }
        do {
            let fh = try FileHandle(forWritingTo: tmp)
            defer { try? fh.close() }
            try fh.write(contentsOf: data)
            try fh.synchronize()
            if exists {
                if let perms { try fm.setAttributes([.posixPermissions: perms], ofItemAtPath: tmp.path) }
                _ = try fm.replaceItemAt(target, withItemAt: tmp)
            } else {
                try fm.moveItem(at: tmp, to: target)
            }
        } catch {
            try? fm.removeItem(at: tmp)
            throw error
        }
        return data
    }
}
