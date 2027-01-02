// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import PDFKit
import PryCore

/// A PDF, shown with PDFKit rather than Quick Look so that it can be searched.
final class PDFViewer: NSView, NSMenuItemValidation {
    private let pdf = PDFView()
    private let document: PDFDocument
    private var findBar: FindBar?
    /// A common letter in a long PDF is hundreds of thousands of hits: too many to highlight.
    static let maxHits = 1000
    private(set) var hits: [PDFSelection] = []
    private var current = 0

    /// Nil for anything PDFKit can't show straight away, including a locked PDF.
    init?(url: URL) {
        guard url.pathExtension.lowercased() == "pdf", let document = PDFDocument(url: url), !document.isLocked else { return nil }
        self.document = document
        PDFForms.lock(document)
        super.init(frame: .zero)
        pdf.autoScales = true
        pdf.backgroundColor = .black
        pdf.document = document
        pdf.autoresizingMask = [.width, .height]
        addSubview(pdf)
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(found), name: .PDFDocumentDidFindMatch, object: document)
        center.addObserver(self, selector: #selector(ended), name: .PDFDocumentDidEndFind, object: document)
    }
    required init?(coder: NSCoder) { fatalError() }
    deinit {
        NotificationCenter.default.removeObserver(self)
        document.cancelFindString()
    }

    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { window?.makeFirstResponder(pdf) ?? false }

    override func layout() {
        super.layout()
        pdf.frame = bounds
        findBar?.place(in: bounds)
    }

    override func performTextFinderAction(_ sender: Any?) { find(sender) }
    @objc func performFindPanelAction(_ sender: Any?) { find(sender) }
    func validateMenuItem(_ item: NSMenuItem) -> Bool { true }

    private func find(_ sender: Any?) {
        guard let tag = (sender as? NSValidatedUserInterfaceItem)?.tag else { return }
        switch NSTextFinder.Action(rawValue: tag) {
        case .showFindInterface: openFind()
        case .nextMatch: if findBar == nil { openFind() } else { step(backward: false) }
        case .previousMatch: if findBar == nil { openFind() } else { step(backward: true) }
        case .hideFindInterface: closeFind()
        default: break
        }
    }

    override func cancelOperation(_ sender: Any?) { closeFind() }

    private func openFind() {
        if findBar == nil {
            let bar = FindBar()
            bar.onChange = { [weak self] in self?.search(self?.findBar?.query ?? "") }
            bar.onStep = { [weak self] in self?.step(backward: $0) }
            bar.onClose = { [weak self] in self?.closeFind() }
            findBar = bar
            addSubview(bar)
            bar.place(in: bounds)
        }
        findBar?.focus()
    }

    private func clear() {
        document.cancelFindString()
        hits = []
        current = 0
        pdf.highlightedSelections = nil
        pdf.clearSelection()
        findBar?.status = ""
    }

    private func closeFind() {
        guard findBar != nil else { return }
        clear()
        findBar?.removeFromSuperview()
        findBar = nil
        window?.makeFirstResponder(pdf)
    }

    func search(_ query: String) {
        clear()
        guard !query.isEmpty else { return }
        findBar?.status = "searching…"
        document.beginFindString(query, withOptions: .caseInsensitive)
    }

    @objc private func found(_ n: Notification) {
        guard hits.count < Self.maxHits, let hit = n.userInfo?["PDFDocumentFoundSelection"] as? PDFSelection else { return }
        hit.color = .systemYellow
        hits.append(hit)
        if hits.count == 1 { show() }
        if hits.count == Self.maxHits { document.cancelFindString() }   // which reports the end
    }

    @objc private func ended() {
        pdf.highlightedSelections = hits.isEmpty ? nil : hits
        if hits.isEmpty { findBar?.status = "not found" } else { show() }
    }

    private func step(backward: Bool) {
        guard !hits.isEmpty else { return }
        current = (current + (backward ? hits.count - 1 : 1)) % hits.count
        show()
    }

    private func show() {
        let hit = hits[current]
        pdf.setCurrentSelection(hit, animate: false)
        pdf.go(to: hit)
        findBar?.status = "\(current + 1) of \(hits.count)\(hits.count == Self.maxHits ? "+" : "")"
    }
}
