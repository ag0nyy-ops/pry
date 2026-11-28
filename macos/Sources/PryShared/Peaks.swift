// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// Waveform peaks: one (min, max) pair per `bucketSamples` mono samples.
/// ffmpeg decodes to mono f32 at `sampleRate`, so a bucket is 10 ms.
public struct Peaks: Sendable {
    public static let sampleRate = 8000   // ponytail: resampling softens peaks a little; native rate if it ever looks wrong
    public static let bucketSamples = 80
    public static var bucketsPerSecond: Double { Double(sampleRate) / Double(bucketSamples) }

    /// Interleaved min, max.
    public private(set) var values: [Float] = []
    private var lo: Float = 0, hi: Float = 0, n = 0

    public init(values: [Float] = []) { self.values = values }

    public var count: Int { values.count / 2 }

    public mutating func feed<C: Collection>(_ samples: C) where C.Element == Float {
        for s in samples {
            if n == 0 { lo = s; hi = s } else { lo = min(lo, s); hi = max(hi, s) }
            n += 1
            if n == Self.bucketSamples { values.append(lo); values.append(hi); n = 0 }
        }
    }

    public mutating func finish() {
        if n > 0 { values.append(lo); values.append(hi); n = 0 }
    }

    /// Min/max for each of `columns` columns spanning `totalBuckets` buckets
    /// (the full duration, so a partly decoded file fills from the left).
    /// Columns with no decoded data yet are nil.
    public func columns(_ columns: Int, totalBuckets: Int) -> [(Float, Float)?] {
        guard columns > 0 else { return [] }
        let total = max(totalBuckets, count, 1)
        return (0..<columns).map { c in
            let a = c * total / columns
            let b = max(a + 1, (c + 1) * total / columns)
            guard a < count else { return nil }
            var l = Float.greatestFiniteMagnitude, h = -Float.greatestFiniteMagnitude
            for i in a..<min(b, count) { l = min(l, values[2 * i]); h = max(h, values[2 * i + 1]) }
            return (l, h)
        }
    }

    /// Cache key from path, size and modification time.
    public static func cacheKey(path: String, size: UInt64, mtime: Double) -> String {
        var hash: UInt64 = 0xcbf29ce484222325                       // FNV-1a 64
        for b in "\(path)|\(size)|\(mtime)".utf8 { hash = (hash ^ UInt64(b)) &* 0x100000001b3 }
        return String(hash, radix: 16)
    }
}
