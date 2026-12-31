// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import PryShared

/// The strip under audio and video: a scrubber with a time readout, and the chop
/// tool (mark a start and an end, save that part as a new file). Spec: docs/timeline.md.
final class TimelineView: NSView {
    static let height: CGFloat = 50

    var duration = 0.0 { didSet { if duration != oldValue { refresh() } } }
    var position = 0.0 { didSet { if position != oldValue { refresh() } } }
    var playing = true { didSet { if playing != oldValue { refresh() } } }
    var hasVideo = false { didSet { if hasVideo != oldValue { refresh() } } }
    var marks = ClipMarks() { didSet { if marks != oldValue { saved = nil; note = nil; refresh() } } }
    var note: String? { didSet { refresh() } }
    var saved: URL? { didSet { refresh() } }
    var busy = false { didSet { refresh() } }
    private var exact = false

    var onToggle: (() -> Void)?
    var onSeek: ((Double) -> Void)?   // fraction of the length
    var onSave: ((Double, Double, Bool) -> Void)?

    private let time = NSTextField(labelWithString: "")
    private let info = NSTextField(labelWithString: "")
    private lazy var play = button("pause", #selector(togglePlay))
    private lazy var setIn = button("set start", #selector(markStart))
    private lazy var setOut = button("set end", #selector(markEnd))
    private lazy var clear = button("clear", #selector(clearMarks))
    private lazy var precise = button("□ exact", #selector(toggleExact))
    private lazy var save = button("save clip", #selector(saveClip))
    private lazy var show = button("show in Finder", #selector(reveal))

    private enum Drag { case head, start, end }
    private var drag: Drag?

    override init(frame: NSRect) {
        super.init(frame: frame)
        for l in [time, info] {
            l.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
            l.textColor = NSColor(white: 0.85, alpha: 1)
            l.lineBreakMode = .byTruncatingTail
            addSubview(l)
        }
        info.textColor = NSColor(white: 0.5, alpha: 1)
        for b in [play, setIn, setOut, clear, precise, save, show] { addSubview(b) }
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }

    private func button(_ title: String, _ action: Selector) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.isBordered = false
        b.font = .systemFont(ofSize: 12)
        b.contentTintColor = .lightGray
        b.refusesFirstResponder = true   // the bare keys stay with the player
        return b
    }

    private var track: NSRect { NSRect(x: 14, y: 6, width: max(1, bounds.width - 28), height: 16) }
    private func x(_ t: Double) -> CGFloat { track.minX + CGFloat(duration > 0 ? min(1, max(0, t / duration)) : 0) * track.width }

    private func refresh() {
        play.title = playing ? "pause" : "play"
        time.stringValue = duration > 0 ? "\(Clip.stamp(position)) / \(Clip.stamp(duration))" : Clip.stamp(position)
        setIn.isEnabled = duration > 0
        setOut.isEnabled = duration > 0
        clear.isHidden = marks.isEmpty
        precise.isHidden = marks.isEmpty || !hasVideo
        precise.title = exact ? "■ exact" : "□ exact"
        save.isHidden = marks.isEmpty
        save.isEnabled = !busy && marks.range(duration: duration) != nil
        show.isHidden = saved == nil
        if let note {
            info.stringValue = note
        } else if let r = marks.range(duration: duration) {
            info.stringValue = "\(Clip.stamp(r.end - r.start)) clip · \(exact && hasVideo ? "re-encoded mp4" : "lossless, starts on a keyframe")"
        } else {
            info.stringValue = ""
        }
        needsLayout = true
        needsDisplay = true
    }

    override func layout() {
        super.layout()
        var left: CGFloat = 10
        for v in [play, time, setIn, setOut, clear, precise, save, show] where !v.isHidden {
            v.sizeToFit()
            let w = v === time ? 130 : v.frame.width + 8
            v.frame = NSRect(x: left, y: 36 - v.frame.height / 2, width: w, height: v.frame.height)
            left += w + 4
        }
        info.sizeToFit()
        info.frame = NSRect(x: left + 8, y: 36 - info.frame.height / 2, width: max(0, bounds.width - left - 18), height: info.frame.height)
    }

    override func draw(_ dirty: NSRect) {
        NSColor.black.setFill()
        bounds.fill()
        NSColor(white: 0.11, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
        let t = track, mid = t.midY
        NSColor(white: 0.19, alpha: 1).setFill()
        NSRect(x: t.minX, y: mid - 1.5, width: t.width, height: 3).fill()
        guard duration > 0 else { return }
        NSColor(white: 0.6, alpha: 1).setFill()
        NSRect(x: t.minX, y: mid - 1.5, width: x(position) - t.minX, height: 3).fill()
        if let r = marks.range(duration: duration) {
            NSColor(white: 1, alpha: 0.25).setFill()
            NSRect(x: x(r.start), y: mid - 5, width: x(r.end) - x(r.start), height: 10).fill(using: .sourceOver)
        }
        NSColor.white.setFill()
        for (mark, dir) in [(marks.start, CGFloat(1)), (marks.end, CGFloat(-1))] {
            guard let mark else { continue }
            let mx = x(mark)
            NSRect(x: mx - 1, y: t.minY, width: 2, height: t.height).fill()
            NSRect(x: min(mx, mx + 5 * dir), y: t.minY, width: 5, height: 2).fill()
            NSRect(x: min(mx, mx + 5 * dir), y: t.maxY - 2, width: 5, height: 2).fill()
        }
        NSBezierPath(ovalIn: NSRect(x: x(position) - 5, y: mid - 5, width: 10, height: 10)).fill()
    }

    // MARK: scrubbing

    override func mouseDown(with e: NSEvent) {
        let p = convert(e.locationInWindow, from: nil)
        guard duration > 0, p.y <= track.maxY + 4 else { return }
        if let s = marks.start, abs(x(s) - p.x) <= 7 { drag = .start }
        else if let end = marks.end, abs(x(end) - p.x) <= 7 { drag = .end }
        else { drag = .head }
        move(to: p.x)
    }
    override func mouseDragged(with e: NSEvent) { move(to: convert(e.locationInWindow, from: nil).x) }
    override func mouseUp(with e: NSEvent) { drag = nil }

    private func move(to px: CGFloat) {
        guard let drag else { return }
        var t = Double(min(1, max(0, (px - track.minX) / track.width))) * duration
        switch drag {
        case .head: break
        case .start:
            t = min(t, marks.end.map { max(0, $0 - ClipMarks.minimum) } ?? duration)
            marks.setStart(t)
        case .end:
            t = max(t, marks.start.map { $0 + ClipMarks.minimum } ?? 0)
            marks.setEnd(t)
        }
        onSeek?(t / duration)   // the picture follows whatever is being dragged
    }

    // MARK: buttons

    @objc private func togglePlay() { onToggle?() }
    @objc func markStart() { if duration > 0 { marks.setStart(position) } }
    @objc func markEnd() { if duration > 0 { marks.setEnd(position) } }
    @objc private func clearMarks() { marks = ClipMarks() }
    @objc private func toggleExact() { exact.toggle(); refresh() }
    @objc func saveClip() {
        guard !busy, let r = marks.range(duration: duration) else { return }
        onSave?(r.start, r.end, exact && hasVideo)
    }
    @objc private func reveal() { if let saved { NSWorkspace.shared.activateFileViewerSelecting([saved]) } }
}
