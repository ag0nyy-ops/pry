// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import PryCore

/// The text editor: read-only until "edit" (⌘⇧E), saved in the encoding and
/// line endings it was opened with. Nothing it shows is logged or cached.
final class EditorView: NSView, NSTextViewDelegate {
    /// Above this, files are edited without shading.
    private static let maxHighlightBytes = 300_000

    let url: URL
    private let encoding: TextEncoding
    private let newline: String
    private let highlight: Highlight?
    private let storage = NSTextStorage()
    private let lm = NSLayoutManager()
    private let text: CodeTextView
    private let scroll = NSScrollView()
    private let status = NSTextField(labelWithString: "")
    private var note: String?
    private var pending: DispatchWorkItem?
    /// The bytes as last read or written, to notice another program's changes.
    private var disk: Data
    private var leaving = false
    private let history = UndoManager()   // this file's own history, not the window's

    private(set) var editing = false
    private(set) var dirty = false
    var onChange: (() -> Void)?

    var zoom: CGFloat = 1 { didSet { if zoom != oldValue { applyFont() } } }

    init(url: URL, contents: String, encoding: TextEncoding, disk: Data, zoom: CGFloat) {
        self.url = url
        self.disk = disk
        self.encoding = encoding
        self.newline = TextFile.newline(of: contents)
        self.highlight = contents.utf8.count <= Self.maxHighlightBytes ? Highlight.forFile(url.lastPathComponent) : nil
        self.zoom = zoom
        // TextKit 1: no wrapping, and only the visible part is laid out.
        storage.addLayoutManager(lm)
        lm.allowsNonContiguousLayout = true
        let container = NSTextContainer(size: NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude))
        container.widthTracksTextView = false
        lm.addTextContainer(container)
        text = CodeTextView(frame: .zero, textContainer: container)
        super.init(frame: .zero)

        text.newline = newline
        text.minSize = .zero
        text.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = true
        text.autoresizingMask = [.width, .height]
        text.isRichText = false
        text.isEditable = false
        text.allowsUndo = true
        text.usesFindBar = true
        text.isIncrementalSearchingEnabled = true
        // Code and .env files must hold exactly what was typed.
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.isAutomaticTextReplacementEnabled = false
        text.isAutomaticSpellingCorrectionEnabled = false
        text.isAutomaticLinkDetectionEnabled = false
        text.isAutomaticDataDetectionEnabled = false
        text.isAutomaticTextCompletionEnabled = false
        text.isContinuousSpellCheckingEnabled = false
        text.isGrammarCheckingEnabled = false
        text.smartInsertDeleteEnabled = false
        text.inlinePredictionType = .no
        text.backgroundColor = .black
        text.insertionPointColor = .white
        text.textContainerInset = NSSize(width: 6, height: 6)
        text.delegate = self
        text.string = contents
        applyFont()

        scroll.documentView = text
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = true
        scroll.backgroundColor = .black
        addSubview(scroll)
        status.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        status.textColor = NSColor(white: 0.6, alpha: 1)
        status.lineBreakMode = .byTruncatingTail
        addSubview(status)
        // The text goes up first; shading a large file takes long enough to notice.
        scheduleShade(after: 0.05)
        refresh()
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layout() {
        super.layout()
        let bar: CGFloat = 20
        status.frame = NSRect(x: 10, y: 3, width: bounds.width - 20, height: 14)
        scroll.frame = NSRect(x: 0, y: bar, width: bounds.width, height: max(0, bounds.height - bar))
    }

    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { window?.makeFirstResponder(text) ?? false }
    func focus() { window?.makeFirstResponder(text) }

    private func applyFont() {
        let font = NSFont.monospacedSystemFont(ofSize: 12 * zoom, weight: .regular)
        let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor(white: 0.85, alpha: 1)]
        text.typingAttributes = attrs
        storage.setAttributes(attrs, range: NSRange(location: 0, length: storage.length))
    }

    /// Grey levels, drawn over the text without touching it or its undo history.
    private func shade() {
        let all = NSRange(location: 0, length: storage.length)
        lm.removeTemporaryAttribute(.foregroundColor, forCharacterRange: all)
        guard let highlight, storage.length <= Self.maxHighlightBytes else { return }
        for (range, shade) in highlight.spans(storage.string) {
            let grey: CGFloat
            switch shade {
            case .comment: grey = 0.46
            case .string: grey = 0.63
            case .number: grey = 0.74
            case .keyword, .key: grey = 1
            }
            lm.addTemporaryAttribute(.foregroundColor, value: NSColor(white: grey, alpha: 1), forCharacterRange: range)
        }
    }

    func textDidChange(_ notification: Notification) {
        note = nil
        setDirty(true)
        scheduleShade(after: 0.2)
    }

    private func scheduleShade(after delay: Double) {
        pending?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.shade() }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    func textViewDidChangeSelection(_ notification: Notification) { refresh() }

    func undoManager(for view: NSTextView) -> UndoManager? { history }

    private func setDirty(_ d: Bool) {
        let changed = d != dirty
        dirty = d
        window?.isDocumentEdited = d
        refresh()
        if changed { onChange?() }
    }

    private func refresh() {
        let line = TextFile.lineNumber(in: storage.mutableString, at: text.selectedRange().location)
        var parts = ["Ln \(line)"]
        if let h = highlight { parts.append(h.name) }
        if let e = encoding.label { parts.append(e) }
        if newline == "\r\n" { parts.append("crlf") }
        parts.append(editing ? (dirty ? "editing, unsaved" : "editing") : "read-only (⌘⇧E to edit)")
        if let note { parts.append(note) }
        status.stringValue = parts.joined(separator: " · ")
    }

    /// Another file is on its way in: nothing typed from here on could be saved.
    func lockForLeaving() {
        leaving = true
        text.isEditable = false
    }

    func toggleEditing() {
        guard !leaving else { return }
        editing.toggle()
        text.isEditable = editing
        if editing { focus() }
        refresh()
        onChange?()
    }

    @discardableResult
    func save() -> Bool {
        guard dirty else { return true }
        if TextFile.changed(url, since: disk) {
            let alert = NSAlert()
            alert.messageText = "\(url.lastPathComponent) was changed or deleted by another program"
            alert.informativeText = "Saving replaces what is there now with your version."
            alert.addButton(withTitle: "Cancel")
            alert.addButton(withTitle: "Save Anyway")
            guard alert.runModal() == .alertSecondButtonReturn else { return false }
        }
        do {
            disk = try TextFile.save(text.string, encoding, to: url)
            note = "saved"
            setDirty(false)
            return true
        } catch {
            let alert = NSAlert()
            alert.messageText = "Couldn’t save \(url.lastPathComponent)"
            alert.informativeText = error.localizedDescription
            alert.runModal()
            return false
        }
    }

    /// Before anything that would drop unsaved edits. True means go ahead.
    func confirmLeave() -> Bool {
        guard dirty else { return true }
        let alert = NSAlert()
        alert.messageText = "Save changes to \(url.lastPathComponent)?"
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Don’t Save")
        switch alert.runModal() {
        case .alertFirstButtonReturn: return save()
        case .alertSecondButtonReturn: return false
        default:
            setDirty(false)
            return true
        }
    }
}

/// Keeps the file's own line ending and indent style while typing.
final class CodeTextView: NSTextView {
    var newline = "\n"

    /// The live text, without bridging the whole document on every key.
    private var contents: NSString { textStorage?.mutableString ?? (string as NSString) }

    private var currentLine: String {
        let s = contents
        let range = s.lineRange(for: NSRange(location: selectedRange().location, length: 0))
        return s.substring(with: range)
    }

    /// Escape closes the find bar from the text too, as it does on Windows.
    override func cancelOperation(_ sender: Any?) {
        guard enclosingScrollView?.isFindBarVisible == true else { return }
        let hide = NSMenuItem()
        hide.tag = NSTextFinder.Action.hideFindInterface.rawValue
        performTextFinderAction(hide)
    }

    override func insertNewline(_ sender: Any?) {
        let indent = TextFile.indent(in: contents, at: selectedRange().location)
        insertText(newline + indent, replacementRange: selectedRange())
    }

    override func insertTab(_ sender: Any?) {
        insertText(currentLine.hasPrefix("\t") ? "\t" : "    ", replacementRange: selectedRange())
    }

    override func paste(_ sender: Any?) {
        guard isEditable, let s = NSPasteboard.general.string(forType: .string) else { return }
        var clean = s.replacingOccurrences(of: "\r\n", with: "\n")
        if newline == "\r\n" { clean = clean.replacingOccurrences(of: "\n", with: "\r\n") }
        insertText(clean, replacementRange: selectedRange())
    }
}
