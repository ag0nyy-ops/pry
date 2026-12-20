// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import PryCore

/// Text or hex view over a memory-mapped file. Draws only the visible rows straight
/// from the mapping, so a 4 GB file opens without being read into memory.
/// (NSTableView keeps ~25 bytes per row: 1.6 GB of memory for a 1 GB hex dump.)
final class RowsView: NSView {
    private var data = Data()
    private var lines: LineIndex?
    private var rowCount = 0
    private var top = 0.0          // first visible row, fractional for smooth scrolling
    private var left: CGFloat = 0  // horizontal offset
    private var contentChars = 0   // widest row, in characters
    private let hex: Bool
    var isHex: Bool { hex }
    private var hexWidth: Int
    private var anchor: Int?, cursor: Int?   // row selection
    private let scroller = NSScroller()

    static let fontSize: CGFloat = 12
    private var attrs: [NSAttributedString.Key: Any] = [:]
    private var rowH: CGFloat = 0
    private var charW: CGFloat = 0
    private let pad: CGFloat = 4
    private var contentWidth: CGFloat { CGFloat(contentChars) * charW + 2 * pad }

    /// Quick action zoom, a factor on the 12 pt font. Rows, row height and selection scale; the bar doesn't.
    var zoom: CGFloat = 1 {
        didSet {
            guard zoom != oldValue else { return }
            left *= zoom / oldValue
            applyFont()
            clampAndRefresh()
        }
    }

    private func applyFont() {
        let font = NSFont.monospacedSystemFont(ofSize: Self.fontSize * zoom, weight: .regular)
        attrs = [.font: font, .foregroundColor: NSColor(white: 0.9, alpha: 1)]
        rowH = ceil(font.ascender - font.descender + font.leading) + 2
        charW = ("0" as NSString).size(withAttributes: [.font: font]).width
    }

    /// Quick action bytes per hex row. Keeps the byte at the top of the view in place.
    func setHexWidth(_ w: Int) {
        guard hex, w != hexWidth else { return }
        top = QuickActions.hexTop(top, from: hexWidth, to: w)
        anchor = nil; cursor = nil
        hexWidth = w
        if !data.isEmpty { contentChars = Hex.rowLength(width: w) }
        grow()
    }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    init(url: URL, hex: Bool, zoom: CGFloat = 1, hexWidth: Int = Hex.bytesPerRow) {
        self.hex = hex
        self.hexWidth = hexWidth
        self.zoom = zoom
        super.init(frame: .zero)
        applyFont()
        scroller.scrollerStyle = .overlay
        scroller.knobStyle = .light
        scroller.target = self
        scroller.action = #selector(scrolled)
        scroller.isHidden = true
        addSubview(scroller)
        setAccessibilityElement(true)
        setAccessibilityRole(.textArea)

        // Mapping and the first index chunk happen off the main thread.
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            guard let d = try? Data(contentsOf: url, options: .mappedIfSafe) else {
                DispatchQueue.main.async { self?.ready(Data(), nil, width: 0) }
                return
            }
            if hex {
                DispatchQueue.main.async { guard let self else { return }; self.ready(d, nil, width: Hex.rowLength(width: self.hexWidth)) }
                return
            }
            let idx = LineIndex(data: d)
            var more = idx.scan(chunk: 1 << 20)
            let widest = (0..<min(idx.lineCount, 2000)).map { idx.range(ofLine: $0)?.count ?? 0 }.max() ?? 0
            DispatchQueue.main.async { self?.ready(d, idx, width: widest) }
            // Index the rest in the background, growing the view as it goes.
            var last = Date()
            while more {
                guard self != nil else { return }
                more = idx.scan()
                if !more || Date().timeIntervalSince(last) > 0.1 {
                    last = Date()
                    DispatchQueue.main.async { self?.grow() }
                }
            }
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func ready(_ d: Data, _ idx: LineIndex?, width: Int) {
        data = d
        lines = idx
        contentChars = width
        grow()
        // Rows are drawn when this run loop pass ends.
        DispatchQueue.main.async { Bench.mark("rows_ms"); Bench.finish() }
    }

    private func grow() {
        rowCount = lines?.lineCount ?? Hex.rowCount(data.count, width: hexWidth)
        clampAndRefresh()
    }

    private func text(row: Int) -> String { lines?.line(row) ?? Hex.row(row, in: data, width: hexWidth) }

    // MARK: geometry

    private var visibleRows: Double { Double(bounds.height / rowH) }
    private var maxTop: Double { max(0, Double(rowCount) - visibleRows + 1) }

    private func clampAndRefresh() {
        top = min(max(0, top), maxTop)
        left = min(max(0, left), max(0, contentWidth - bounds.width))
        scroller.isHidden = maxTop <= 0
        scroller.knobProportion = CGFloat(min(1, visibleRows / max(1, Double(rowCount))))
        scroller.doubleValue = maxTop > 0 ? top / maxTop : 0
        needsDisplay = true
    }

    override func layout() {
        super.layout()
        let w = NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay)
        scroller.frame = NSRect(x: bounds.width - w, y: 0, width: w, height: bounds.height)
        clampAndRefresh()
    }

    override func draw(_ dirty: NSRect) {
        NSColor.black.setFill()
        dirty.fill()
        let first = Int(top)
        let yOff = CGFloat(top - Double(first)) * rowH
        let skip = Int(left / charW)                       // monospaced: skip whole characters
        let maxChars = Int(bounds.width / charW) + 2
        let sel = selection
        for i in 0...Int(visibleRows + 1) {
            let row = first + i
            guard row < rowCount else { break }
            let y = CGFloat(i) * rowH - yOff
            if let sel, sel.contains(row) {
                NSColor(white: 0.25, alpha: 1).setFill()
                NSRect(x: 0, y: y, width: bounds.width, height: rowH).fill()
            }
            let s = text(row: row)
            guard s.count > skip else { continue }
            let visible = String(s.dropFirst(skip).prefix(maxChars))
            (visible as NSString).draw(at: NSPoint(x: pad - left + CGFloat(skip) * charW, y: y + 1), withAttributes: attrs)
        }
    }

    // MARK: scrolling

    override func scrollWheel(with e: NSEvent) {
        let dy = e.hasPreciseScrollingDeltas ? Double(e.scrollingDeltaY / rowH) : Double(e.scrollingDeltaY) * 3
        let dx = e.hasPreciseScrollingDeltas ? e.scrollingDeltaX : e.scrollingDeltaX * charW * 3
        top -= dy
        left -= dx
        clampAndRefresh()
    }

    @objc private func scrolled() {
        switch scroller.hitPart {
        case .decrementPage: top -= visibleRows - 1
        case .incrementPage: top += visibleRows - 1
        default: top = scroller.doubleValue * maxTop
        }
        clampAndRefresh()
    }

    override func keyDown(with e: NSEvent) {
        let page = visibleRows - 1
        switch Int(e.keyCode) {
        case 126: top -= 1          // up
        case 125: top += 1          // down
        case 116: top -= page       // page up
        case 121, 49: top += page   // page down, space
        case 115: top = 0           // home
        case 119: top = maxTop      // end
        case 123: left -= charW * 8 // left
        case 124: left += charW * 8 // right
        default: return super.keyDown(with: e)
        }
        clampAndRefresh()
    }

    /// ⌘= zooms in like ⌘+ (the menu shows ⌘+, which needs Shift on most layouts).
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        if e.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command, e.charactersIgnoringModifiers == "=" {
            Viewer.shared.stepZoom(1)
            return true
        }
        return super.performKeyEquivalent(with: e)
    }

    // MARK: selection and copy

    private var selection: ClosedRange<Int>? {
        guard let a = anchor, let c = cursor else { return nil }
        return min(a, c)...max(a, c)
    }

    private func row(at e: NSEvent) -> Int {
        let y = convert(e.locationInWindow, from: nil).y
        return min(max(0, Int(top + Double(y / rowH))), max(0, rowCount - 1))
    }

    override func mouseDown(with e: NSEvent) {
        window?.makeFirstResponder(self)
        let r = row(at: e)
        if e.modifierFlags.contains(.shift), anchor != nil { cursor = r } else { anchor = r; cursor = r }
        needsDisplay = true
    }

    override func mouseDragged(with e: NSEvent) {
        cursor = row(at: e)
        let y = convert(e.locationInWindow, from: nil).y
        if y < 0 { top -= 1 } else if y > bounds.height { top += 1 }   // drag past the edge scrolls
        clampAndRefresh()
    }

    override func selectAll(_ sender: Any?) {
        guard rowCount > 0 else { return }
        anchor = 0; cursor = rowCount - 1
        needsDisplay = true
    }

    @objc func copy(_ sender: Any?) {
        guard let sel = selection else { return }
        // ponytail: copies at most 100k rows; a "save selection" command if people need more.
        let rows = sel.lowerBound...min(sel.upperBound, sel.lowerBound + 99_999)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(rows.map(text(row:)).joined(separator: "\n"), forType: .string)
    }

    override func accessibilityValue() -> Any? {
        let first = Int(top)
        return (first..<min(rowCount, first + Int(visibleRows) + 1)).map(text(row:)).joined(separator: "\n")
    }
}
