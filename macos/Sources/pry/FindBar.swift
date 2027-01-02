// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit

/// The find bar of the views that have none of their own: large text files and PDFs.
/// Return or ⌘G is the next match, with Shift the one before, and Escape closes.
final class FindBar: NSView, NSSearchFieldDelegate {
    var onChange: (() -> Void)?
    var onStep: ((_ backward: Bool) -> Void)?
    var onClose: (() -> Void)?
    private let field = NSSearchField()
    private let label = NSTextField(labelWithString: "")

    var query: String { field.stringValue }
    var status: String {
        get { label.stringValue }
        set { label.stringValue = newValue }
    }

    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: 440, height: 30))
        wantsLayer = true
        layer?.backgroundColor = NSColor(white: 0.12, alpha: 1).cgColor
        field.frame = NSRect(x: 6, y: 4, width: 200, height: 22)
        field.delegate = self
        field.sendsWholeSearchString = true
        field.setAccessibilityLabel("find")
        label.frame = NSRect(x: 212, y: 7, width: 90, height: 16)
        label.font = .systemFont(ofSize: 11)
        label.textColor = .lightGray
        addSubview(field)
        addSubview(label)
        var x: CGFloat = 304
        for (title, action) in [("previous", #selector(previous)), ("next", #selector(next)), ("done", #selector(done))] {
            let b = NSButton(title: title, target: self, action: action)
            b.isBordered = false
            b.font = .systemFont(ofSize: 12)
            b.contentTintColor = .lightGray
            b.sizeToFit()
            b.frame.origin = NSPoint(x: x, y: (30 - b.frame.height) / 2)
            addSubview(b)
            x += b.frame.width + 8
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    /// Top right of a view, whichever way up it is.
    func place(in bounds: NSRect) {
        let y = superview?.isFlipped == true ? 0 : bounds.height - frame.height
        setFrameOrigin(NSPoint(x: max(0, bounds.width - frame.width - 18), y: y))
    }

    func focus() {
        window?.makeFirstResponder(field)
        field.selectText(nil)
    }

    @objc private func previous() { onStep?(true) }
    @objc private func next() { onStep?(false) }
    @objc private func done() { onClose?() }

    func controlTextDidChange(_ n: Notification) { onChange?() }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        switch command {
        case #selector(insertNewline(_:)): onStep?(NSApp.currentEvent?.modifierFlags.contains(.shift) == true)
        case #selector(cancelOperation(_:)): onClose?()
        default: return false
        }
        return true
    }

    // The field's own text view would otherwise swallow the menu's ⌘G.
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        let flags = e.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock)
        if e.charactersIgnoringModifiers?.lowercased() == "g", flags == .command || flags == [.command, .shift] {
            onStep?(flags.contains(.shift))
            return true
        }
        return super.performKeyEquivalent(with: e)
    }
}
