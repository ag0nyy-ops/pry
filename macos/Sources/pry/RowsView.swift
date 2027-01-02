// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import PryCore

/// Text or hex view over a memory-mapped file. Draws only the visible rows straight
/// from the mapping, so a 4 GB file opens without being read into memory.
/// (NSTableView keeps ~25 bytes per row: 1.6 GB of memory for a 1 GB hex dump.)
final class RowsView: NSView, NSMenuItemValidation {
    private var data = Data()
    private let url: URL
    private var loads = 0          // a reload makes the one before it stale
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
    private var findBar: FindBar?
    private var match: LineIndex.Match?
    private var searches = 0       // a newer search makes the one before it stale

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
        self.url = url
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
        load()
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Reading past the end of a mapped file that another program has since cut
    /// short kills the app, so a shorter file is mapped again before it is read.
    private func checkSize() {
        guard !data.isEmpty else { return }
        let size = (try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.fileSizeKey]))?.fileSize
        guard let size, size < data.count else { return }
        data = Data()
        lines = nil
        match = nil
        searches += 1
        rowCount = 0
        top = 0
        anchor = nil; cursor = nil
        load()
    }

    private func load() {
        loads += 1
        let url = url, hex = hex, gen = loads
        // Mapping and the first index chunk happen off the main thread.
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            guard let d = try? Data(contentsOf: url, options: .mappedIfSafe) else {
                DispatchQueue.main.async { if let self, gen == self.loads { self.ready(Data(), nil, width: 0) } }
                return
            }
            if hex {
                DispatchQueue.main.async { if let self, gen == self.loads { self.ready(d, nil, width: Hex.rowLength(width: self.hexWidth)) } }
                return
            }
            let idx = LineIndex(data: d)
            var more = idx.scan(chunk: 1 << 20)
            let widest = (0..<min(idx.lineCount, 2000)).map { idx.range(ofLine: $0)?.count ?? 0 }.max() ?? 0
            DispatchQueue.main.async { if let self, gen == self.loads { self.ready(d, idx, width: widest) } }
            // Index the rest in the background, growing the view as it goes.
            var last = Date()
            while more {
                guard self != nil else { return }
                let size = (try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.fileSizeKey]))?.fileSize
                guard let size, size >= d.count else { return }
                more = idx.scan()
                if !more || Date().timeIntervalSince(last) > 0.1 {
                    last = Date()
                    DispatchQueue.main.async { self?.grow() }
                }
            }
        }
    }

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
    private func shown(row: Int) -> String { lines?.shown(row) ?? Hex.row(row, in: data, width: hexWidth) }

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
        findBar?.place(in: bounds)
        clampAndRefresh()
    }

    override func draw(_ dirty: NSRect) {
        NSColor.black.setFill()
        dirty.fill()
        checkSize()
        let first = Int(top)
        let yOff = CGFloat(top - Double(first)) * rowH
        let skip = Int(left / charW)                       // monospaced: skip whole characters
        let maxChars = Int(bounds.width / charW) + 2
        let sel = selection
        var widest = contentChars
        for i in 0...Int(visibleRows + 1) {
            let row = first + i
            guard row < rowCount else { break }
            let y = CGFloat(i) * rowH - yOff
            if let sel, sel.contains(row) {
                NSColor(white: 0.25, alpha: 1).setFill()
                NSRect(x: 0, y: y, width: bounds.width, height: rowH).fill()
            }
            let s = shown(row: row)   // tabs expanded, so columns and skipping agree
            let count = s.count
            widest = max(widest, count)
            guard count > skip else { continue }
            let visible = String(s.dropFirst(skip).prefix(maxChars))
            let at = NSPoint(x: pad - left + CGFloat(skip) * charW, y: y + 1)
            guard let query = findBar?.query, !query.isEmpty else {
                (visible as NSString).draw(at: at, withAttributes: attrs)
                continue
            }
            let marked = NSMutableAttributedString(string: visible, attributes: attrs)
            let start = s.prefix(skip).utf16.count
            for hit in LineIndex.matches(of: query, in: visible) {
                let current = match == LineIndex.Match(row: row, range: NSRange(location: start + hit.location, length: hit.length))
                marked.addAttributes(current ? [.backgroundColor: NSColor.systemYellow, .foregroundColor: NSColor.black]
                                             : [.backgroundColor: NSColor(white: 0.4, alpha: 1)], range: hit)
            }
            marked.draw(at: at)
        }
        // A wider line further down the file: let the view scroll that far.
        if widest > contentChars {
            let wide = widest
            DispatchQueue.main.async { [weak self] in
                guard let self, wide > self.contentChars else { return }
                self.contentChars = wide
                self.clampAndRefresh()
            }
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
        case 53 where findBar != nil: return closeFind()   // escape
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

    // MARK: find. The Edit menu's Find items arrive here; hex dumps have none.

    override func performTextFinderAction(_ sender: Any?) { find(sender) }
    @objc func performFindPanelAction(_ sender: Any?) { find(sender) }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(performTextFinderAction(_:)) || item.action == #selector(performFindPanelAction(_:)) { return !hex }
        return true
    }

    private func find(_ sender: Any?) {
        guard !hex, let tag = (sender as? NSValidatedUserInterfaceItem)?.tag else { return }
        switch NSTextFinder.Action(rawValue: tag) {
        case .showFindInterface: openFind()
        case .nextMatch: if findBar == nil { openFind() } else { findNext(backward: false) }
        case .previousMatch: if findBar == nil { openFind() } else { findNext(backward: true) }
        case .hideFindInterface: closeFind()
        default: break
        }
    }

    private func openFind() {
        if findBar == nil {
            let bar = FindBar()
            bar.onChange = { [weak self] in
                self?.match = nil
                self?.findNext(backward: false)
            }
            bar.onStep = { [weak self] in self?.findNext(backward: $0) }
            bar.onClose = { [weak self] in self?.closeFind() }
            findBar = bar
            addSubview(bar)
            bar.place(in: bounds)
        }
        findBar?.focus()
    }

    private func closeFind() {
        searches += 1
        findBar?.removeFromSuperview()
        findBar = nil
        match = nil
        window?.makeFirstResponder(self)
        needsDisplay = true
    }

    /// Searches off the main thread: a large file takes a while to go through.
    private func findNext(backward: Bool) {
        searches += 1
        needsDisplay = true
        guard let bar = findBar, let lines, !bar.query.isEmpty else {
            findBar?.status = ""
            return
        }
        let gen = searches, query = bar.query, url = url, size = data.count
        // From the last hit, or else from the top of the view.
        let row = match?.row ?? Int(top)
        let column = match?.range.location ?? (backward ? Int.max : -1)
        bar.status = "searching…"
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let hit = lines.find(query, row: row, column: column, backward: backward) {
                // Stop when overtaken, or when reading on would run past a file since cut short.
                if DispatchQueue.main.sync(execute: { self?.searches != gen }) { return true }
                let now = (try? url.resolvingSymlinksInPath().resourceValues(forKeys: [.fileSizeKey]))?.fileSize
                return (now ?? 0) < size
            }
            DispatchQueue.main.async {
                guard let self, gen == self.searches else { return }
                self.match = hit
                self.findBar?.status = hit != nil ? "" : lines.isComplete ? "not found" : "not found yet"
                if let hit { self.reveal(hit) }
                self.needsDisplay = true
            }
        }
    }

    private func reveal(_ m: LineIndex.Match) {
        let s = shown(row: m.row)
        contentChars = max(contentChars, s.count)
        top = Double(m.row) - visibleRows / 2
        let x = CGFloat((s as NSString).substring(to: m.range.location).count) * charW
        if x < left || x + CGFloat(m.range.length) * charW > left + bounds.width { left = x - bounds.width / 3 }
        clampAndRefresh()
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
        checkSize()
        guard rows.upperBound < rowCount else { return }
        var out = ""
        var last = rows.lowerBound
        for r in rows {
            out += text(row: r)
            last = r
            if out.utf8.count >= 50_000_000 { break }
            // A long line shown as several rows is copied back as one.
            if r < rows.upperBound, lines?.endsLine(r) ?? true { out += "\n" }
        }
        if last < sel.upperBound { NSSound.beep() }   // cut at 100k rows or 50 MB
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(out, forType: .string)
    }

    override func accessibilityValue() -> Any? {
        checkSize()
        let first = Int(top)
        let end = min(rowCount, first + Int(visibleRows) + 1)
        guard first < end else { return "" }
        return (first..<end).map(text(row:)).joined(separator: "\n")
    }
}
