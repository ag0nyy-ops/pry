// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// Quick actions: the few controls in the top bar that change with what's open.
/// The spec both builds follow is docs/quick-actions.md.
///
/// Plain state and step tables. Nothing is read from disk and nothing runs at
/// startup; a setting only reaches the player or the viewer when it changes.
public struct QuickActions: Equatable, Sendable {
    /// Which set of actions the bar shows.
    public enum Set: Equatable, Sendable {
        case hidden  // nothing open, or still detecting
        case media   // loop, speed
        case text    // zoom
        case hex     // bytes per row, zoom
        case editor  // zoom, edit or save
    }

    /// Playback speeds, 0.5x to 2x in quarter steps.
    public static let speeds: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
    public static let speedDefault = 2

    /// Text and hex zoom, as a factor on the viewer font.
    public static let zooms: [CGFloat] = [0.7, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3]
    public static let zoomDefault = 3

    /// Bytes per hex row.
    public static let hexWidths = [8, 16, 32]
    public static let hexWidthDefault = 16

    public var looping = false
    public var speed = speedDefault
    public var zoom = zoomDefault
    public var hexWidth = hexWidthDefault

    public init() {}

    public var speedValue: Float { Self.speeds[speed] }
    public var zoomValue: CGFloat { Self.zooms[zoom] }
    public var canSlowDown: Bool { speed > 0 }
    public var canSpeedUp: Bool { speed < Self.speeds.count - 1 }
    public var canZoomOut: Bool { zoom > 0 }
    public var canZoomIn: Bool { zoom < Self.zooms.count - 1 }

    /// Moves `ix` by `delta` within a table of `count`, stopping at the ends. True if it moved.
    private static func step(_ ix: inout Int, _ count: Int, _ delta: Int) -> Bool {
        let next = min(max(0, ix + delta), count - 1)
        defer { ix = next }
        return next != ix
    }

    @discardableResult public mutating func stepSpeed(_ delta: Int) -> Bool { Self.step(&speed, Self.speeds.count, delta) }
    @discardableResult public mutating func resetSpeed() -> Bool { defer { speed = Self.speedDefault }; return speed != Self.speedDefault }
    @discardableResult public mutating func stepZoom(_ delta: Int) -> Bool { Self.step(&zoom, Self.zooms.count, delta) }
    @discardableResult public mutating func resetZoom() -> Bool { defer { zoom = Self.zoomDefault }; return zoom != Self.zoomDefault }

    /// "1x", "0.75x", "1.5x": no trailing zeros.
    public static func speedLabel(_ s: Float) -> String {
        var t = String(format: "%.2f", s)
        while t.hasSuffix("0") { t.removeLast() }
        if t.hasSuffix(".") { t.removeLast() }
        return t + "x"
    }

    public static func zoomLabel(_ z: CGFloat) -> String { "\(Int((z * 100).rounded()))%" }

    /// The row that keeps the same byte at the top when the hex width changes.
    public static func hexTop(_ top: Double, from old: Int, to new: Int) -> Double { top * Double(old) / Double(new) }
}
