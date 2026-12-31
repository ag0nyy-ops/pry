// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

public enum Kind: String, Sendable {
    case audio, video, text, binary
}

/// File type detection: magic bytes first, extension second.
public enum Detect {
    /// Bytes of the file header that `kind` needs to see.
    public static let headerSize = 4096

    public static func kind(header h: [UInt8], ext rawExt: String) -> Kind {
        let ext = rawExt.lowercased()
        // UTF-16 text has NUL bytes, so its mark is checked first.
        if has(h, 0, [0xFF, 0xFE]) || has(h, 0, [0xFE, 0xFF]) { return .text }
        // A source file that starts with "ID3" or "OggS" is still source.
        if codeExts.contains(ext) && looksLikeText(h) { return .text }
        if let m = magic(h, ext: ext) { return m }
        if looksLikeText(h) { return .text }
        if audioExts.contains(ext) { return .audio }
        if videoExts.contains(ext) { return .video }
        return .binary
    }

    /// Containers that may or may not carry video: decided by extension, and the
    /// player switches to the waveform if no video track turns up.
    static let audioOnlyContainerExts: Set<String> = ["mka", "weba", "wma", "ra", "m4a", "m4b", "oga", "opus", "spx", "ogg"]

    // Formats whose magic is weak or missing (raw streams). Used only when the content is not text.
    // `ts` is left out on purpose: a .ts that is not an MPEG transport stream is TypeScript.
    static let audioExts: Set<String> = ["mp3", "mp2", "aac", "ac3", "eac3", "dts", "dtshd", "mpc", "amr", "ape", "tak",
                                         "shn", "mod", "xm", "s3m", "it", "wv", "tta", "dsf", "dff", "voc"]
    static let videoExts: Set<String> = ["m2v", "mpv", "h264", "264", "h265", "265", "hevc", "dv", "vob", "mpg", "mpeg", "nsv"]

    /// Extensions that are only ever source, config or plain text.
    static let codeExts: Set<String> = ["txt", "md", "log", "csv", "tsv", "json", "jsonl", "jsonc", "yaml", "yml", "toml", "ini", "cfg", "conf",
                                        "env", "properties", "rs", "swift", "py", "js", "mjs", "cjs", "jsx", "tsx", "css", "scss", "java", "kt",
                                        "c", "h", "cpp", "hpp", "cc", "cs", "go", "rb", "php", "pl", "lua", "r", "dart", "zig", "sh", "bash", "zsh",
                                        "ps1", "bat", "cmd", "sql", "diff", "patch", "lock", "vue", "svelte", "gradle", "cmake"]

    static func magic(_ h: [UInt8], ext: String) -> Kind? {
        func at(_ o: Int, _ s: String) -> Bool { has(h, o, Array(s.utf8)) }
        func at(_ o: Int, _ b: [UInt8]) -> Bool { has(h, o, b) }
        let audioIfExt: Kind = audioOnlyContainerExts.contains(ext) ? .audio : .video

        // Containers
        if at(0, "OggS") { return oggKind(h) }
        if at(0, [0x1A, 0x45, 0xDF, 0xA3]) { return audioIfExt }                          // Matroska / WebM
        if at(0, "RIFF") {
            if at(8, "AVI ") || at(8, "AMV ") || at(8, "CDXA") { return .video }
            if at(8, "WAVE") { return .audio }
        }
        if at(0, [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11]) { return audioIfExt }  // ASF / WMA / WMV
        if at(0, [0xB7, 0xD8, 0x00, 0x20, 0x37, 0x49, 0xDA, 0x11]) { return .video }      // WTV
        if at(0, ".RMF") { return audioIfExt }                                            // RealMedia
        if at(0, [0x2E, 0x72, 0x61, 0xFD]) { return .audio }                              // old RealAudio
        // HEIC, AVIF and Canon CR3 pictures share MP4's box layout.
        if at(4, "ftyp"), ["heic", "heix", "heim", "heis", "hevc", "hevx", "mif1", "msf1", "avif", "avis", "crx "].contains(where: { at(8, $0) }) {
            return .binary
        }
        if at(4, "ftyp") { return audioIfExt }                                            // MP4 / MOV / F4V
        // A PDF can start with nothing but text.
        if at(0, "%PDF-") { return .binary }
        if at(0, "FLV") && h.count > 3 && h[3] == 1 { return .video }
        if at(0, [0x00, 0x00, 0x01, 0xBA]) || at(0, [0x00, 0x00, 0x01, 0xB3]) { return .video } // MPEG PS / ES
        if isTransportStream(h) { return .video }
        if at(0, [0x06, 0x0E, 0x2B, 0x34]) { return .video }                              // MXF
        if at(0, "nut/multimedia container") { return .video }
        if at(0, "DKIF") { return .video }                                                // IVF
        if at(0, "YUV4MPEG2") { return .video }
        if at(0, "NSVf") || at(0, "NSVs") { return .video }
        if at(0, [0x1F, 0x07, 0x00]) && h.count > 3 && (h[3] & 0x3F) == 0x3F { return .video } // DV DIF
        if at(0, "FORM") && (at(8, "AIFF") || at(8, "AIFC")) { return .audio }
        if at(0, "FRM8") { return .audio }                                                // DFF
        if at(0, "caff") || at(0, ".snd") { return .audio }

        // Audio streams
        for s in ["fLaC", "MAC ", "wvpk", "TTA1", "tBaK", "MPCK", "MP+", "#!AMR", "DSD ", "ajkg", "DTSHDHDR",
                  "Creative Voice File", "Extended Module: ", "IMPM", "ID3"] where at(0, s) { return .audio }
        if at(0, [0x0B, 0x77]) { return .audio }                                          // AC-3 / E-AC-3
        if at(0, [0x7F, 0xFE, 0x80, 0x01]) { return .audio }                              // DTS
        if at(44, "SCRM") { return .audio }                                               // S3M
        if h.count >= 1084 {                                                              // ProTracker MOD
            let tag = String(decoding: h[1080..<1084], as: UTF8.self)
            if ["M.K.", "M!K!", "FLT4", "FLT8", "4CHN", "6CHN", "8CHN", "CD81", "OKTA"].contains(tag)
                || (tag.hasSuffix("CH") && Int(tag.prefix(2)) != nil) { return .audio }
        }
        return nil
    }

    /// Ogg: video if the first page names a video codec, else audio.
    static func oggKind(_ h: [UInt8]) -> Kind {
        let videoHeaders: [[UInt8]] = [[0x80] + Array("theora".utf8), [0x01] + Array("video".utf8), Array("OVP80".utf8)]
        return videoHeaders.contains { find(h, $0) } ? .video : .audio
    }

    /// MPEG-TS (188-byte packets) or M2TS (192-byte packets with a 4-byte prefix).
    static func isTransportStream(_ h: [UInt8]) -> Bool {
        for (start, size) in [(0, 188), (4, 192)] {
            let need = start + size * 3
            if h.count > need, (0..<4).allSatisfy({ start + size * $0 >= h.count || h[start + size * $0] == 0x47 }) { return true }
        }
        return false
    }

    /// Text if there are no NUL bytes and almost no control characters.
    /// Valid UTF-8 or a single-byte encoding both count.
    public static func looksLikeText(_ h: [UInt8]) -> Bool {
        if h.isEmpty { return true }
        var control = 0
        for b in h {
            if b == 0 { return false }
            if b < 0x20 && b != 0x09 && b != 0x0A && b != 0x0D && b != 0x0C && b != 0x1B { control += 1 }
        }
        return control * 100 <= h.count
    }

    static func has(_ h: [UInt8], _ o: Int, _ b: [UInt8]) -> Bool {
        guard h.count >= o + b.count else { return false }
        return h[o..<(o + b.count)].elementsEqual(b)
    }

    static func find(_ h: [UInt8], _ needle: [UInt8]) -> Bool {
        guard needle.count <= h.count else { return false }
        for i in 0...(h.count - needle.count) where h[i] == needle[0] && h[i..<(i + needle.count)].elementsEqual(needle) {
            return true
        }
        return false
    }
}
