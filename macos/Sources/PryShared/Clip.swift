// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// The chop tool's marks on the open file, in seconds. A new file starts with none.
public struct ClipMarks: Equatable, Sendable {
    public private(set) var start: Double?
    public private(set) var end: Double?
    /// Shorter than this isn't a clip.
    public static let minimum = 0.1

    public init() {}

    public var isEmpty: Bool { start == nil && end == nil }

    /// Marks the start. An end at or before it is dropped.
    public mutating func setStart(_ t: Double) {
        start = max(0, t)
        if let e = end, e <= t { end = nil }
    }

    /// Marks the end. A start at or after it is dropped.
    public mutating func setEnd(_ t: Double) {
        end = max(0, t)
        if let s = start, s >= t { start = nil }
    }

    /// What "save clip" would cut. A missing start is the beginning; a missing end is the end.
    public func range(duration: Double) -> (start: Double, end: Double)? {
        guard !isEmpty, duration > 0 else { return nil }
        let s = start ?? 0, e = min(end ?? duration, duration)
        return e - s >= Self.minimum ? (s, e) : nil
    }
}

public enum Clip {
    /// ffmpeg's arguments for cutting `start ..< start + length` out of `input`.
    /// `exact` re-encodes to mp4 so the cut lands on the frame; otherwise the
    /// streams are copied, which is lossless and starts on a keyframe.
    public static func arguments(input: URL, output: URL, start: Double, length: Double, exact: Bool) -> [String] {
        var a = ["-nostdin", "-hide_banner", "-v", "error", "-n",
                 "-ss", String(format: "%.3f", start), "-i", input.path, "-t", String(format: "%.3f", length)]
        if exact {
            a += ["-map", "0:V:0", "-map", "0:a:0?", "-c:v", "h264_videotoolbox", "-b:v", "10M",
                  "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]
        } else {
            a += ["-map", "0", "-dn", "-ignore_unknown", "-c", "copy", "-avoid_negative_ts", "make_zero"]
        }
        return a + [output.path]
    }

    /// The clip's name without extension. Cut so that the temporary name made from it
    /// still fits in the 255 bytes a file name may have.
    public static func stem(for source: URL) -> String {
        var s = source.deletingPathExtension().lastPathComponent
        while s.utf8.count > 180 { s.removeLast() }
        return s + " clip"
    }

    /// `dir/stem.ext`, or `dir/stem (1).ext`, `(2)`... whichever doesn't exist.
    public static func unusedURL(in dir: URL, stem: String, ext: String) -> URL {
        var url = dir.appendingPathComponent("\(stem).\(ext)")
        var n = 0
        while FileManager.default.fileExists(atPath: url.path) {
            n += 1
            url = dir.appendingPathComponent("\(stem) (\(n)).\(ext)")
        }
        return url
    }

    /// "1:02.3", with hours when needed.
    public static func stamp(_ seconds: Double) -> String {
        let tenths = Int(max(0, seconds) * 10)
        let s = tenths / 10
        let clock = s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
        return "\(clock).\(tenths % 10)"
    }
}
