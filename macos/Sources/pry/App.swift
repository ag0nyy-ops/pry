// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import CoreAudio
import Quartz
import SwiftUI
import UniformTypeIdentifiers
import PryCore
import PryShared

@main
struct PryApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var delegate
    @ObservedObject var viewer = Viewer.shared

    var body: some Scene {
        Settings { EmptyView() }
            .commands {
                CommandGroup(replacing: .appSettings) {}
                CommandGroup(replacing: .newItem) {
                    Button("Open…") { viewer.openPanel() }.keyboardShortcut("o")
                    Button("Next File") { viewer.step(1) }.keyboardShortcut("]").disabled(viewer.url == nil)
                    Button("Previous File") { viewer.step(-1) }.keyboardShortcut("[").disabled(viewer.url == nil)
                    Divider()
                    Button(viewer.isEditing ? "Stop Editing" : "Edit") { viewer.editor?.toggleEditing() }
                        .keyboardShortcut("e", modifiers: [.command, .shift]).disabled(viewer.editor == nil)
                    Button("Save") { viewer.editor?.save() }.keyboardShortcut("s").disabled(viewer.editor == nil)
                    Divider()
                    Button("Convert…") {}.keyboardShortcut("e").disabled(true)   // v0.3
                }
                // Disabled outside media so the bare keys reach the text and hex views.
                CommandMenu("Playback") {
                  Group {
                    Button("Play/Pause") { viewer.media?.togglePlay() }.keyboardShortcut(.space, modifiers: [])
                    Button("Back 5 Seconds") { viewer.media?.jump(-5) }.keyboardShortcut(.leftArrow, modifiers: [])
                    Button("Forward 5 Seconds") { viewer.media?.jump(5) }.keyboardShortcut(.rightArrow, modifiers: [])
                    Button("Volume Up") { viewer.media?.volume(10) }.keyboardShortcut(.upArrow, modifiers: [])
                    Button("Volume Down") { viewer.media?.volume(-10) }.keyboardShortcut(.downArrow, modifiers: [])
                    Divider()
                    Toggle("Loop", isOn: $viewer.loop).keyboardShortcut("l")
                    Button("Slower") { viewer.stepSpeed(-1) }.keyboardShortcut("[", modifiers: [])
                        .disabled(!viewer.quick.canSlowDown)
                    Button("Faster") { viewer.stepSpeed(1) }.keyboardShortcut("]", modifiers: [])
                        .disabled(!viewer.quick.canSpeedUp)
                    Button("Normal Speed") { viewer.resetSpeed() }.keyboardShortcut(.delete, modifiers: [])
                    Divider()
                    Button("Set Clip Start") { viewer.media?.markIn() }.keyboardShortcut("i", modifiers: [])
                    Button("Set Clip End") { viewer.media?.markOut() }.keyboardShortcut("o", modifiers: [])
                    Button("Save Clip") { viewer.media?.saveClip() }.keyboardShortcut("s", modifiers: [.command, .shift])
                  }
                  .disabled(!viewer.isMedia)
                }
                // Zooms the file's rows, not the window. ⌘= works too (RowsView).
                CommandGroup(after: .toolbar) {
                  Group {
                    Button("Zoom In") { viewer.stepZoom(1) }.keyboardShortcut("+").disabled(!viewer.quick.canZoomIn)
                    Button("Zoom Out") { viewer.stepZoom(-1) }.keyboardShortcut("-").disabled(!viewer.quick.canZoomOut)
                    Button("Actual Size") { viewer.resetZoom() }.keyboardShortcut("0")
                  }
                  .disabled(viewer.rows == nil && viewer.editor == nil)
                }
                // Find: the editor's own bar, and FindBar in the text and PDF views.
                TextEditingCommands()
            }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var openingArgument = false

    override init() {
        Bench.mark("main_ms")
        super.init()
    }

    // The window goes up before AppKit finishes launching: it is the first thing people see.
    // Files passed on the command line start opening right away; Finder opens arrive
    // through application(_:open:) just after this.
    func applicationWillFinishLaunching(_ note: Notification) {
        Bench.armTimeout()
        Viewer.shared.makeWindow()
        // Drawn when this run loop pass ends; the next pass sees it on screen.
        DispatchQueue.main.async { Bench.mark("window_ms") }
        let args = Array(CommandLine.arguments.dropFirst())
        if let path = args.enumerated().first(where: { !$0.element.hasPrefix("-") && ($0.offset == 0 || args[$0.offset - 1] != "--snapshot") })?.element {
            // Next turn: the window draws before anything else happens.
            openingArgument = true
            DispatchQueue.main.async { Viewer.shared.open(URL(fileURLWithPath: path)) }
        }
    }

    func applicationDidFinishLaunching(_ note: Notification) {
        Bench.mark("launched_ms")
        // The argument may not be open yet; finishing now would end --bench before detection.
        if !openingArgument && Viewer.shared.url == nil { Bench.finishIfIdle() }
    }

    func application(_ app: NSApplication, open urls: [URL]) {
        // ponytail: one window, first file wins. Multiple windows if people ask.
        if let url = urls.first { Viewer.shared.open(url) }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ app: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply {
        Viewer.shared.confirmLeave() ? .terminateNow : .terminateCancel
    }
}

/// Every alert goes through here, so that nothing asks on top of a question already up.
enum Ask {
    private(set) static var isUp = false
    static var answer: (NSAlert) -> NSApplication.ModalResponse = { $0.runModal() }   // tests answer here

    @discardableResult
    static func run(_ alert: NSAlert) -> NSApplication.ModalResponse {
        let was = isUp
        isUp = true
        defer { isUp = was }
        return answer(alert)
    }
}

/// Asks about unsaved edits, or a clip still saving, before the window closes.
final class CloseGuard: NSObject, NSWindowDelegate {
    func windowShouldClose(_ sender: NSWindow) -> Bool { Viewer.shared.confirmLeave() }
}

/// Owns the single window and whatever it is showing.
final class Viewer: ObservableObject {
    static let shared = Viewer()

    @Published private(set) var url: URL?
    @Published private(set) var isMedia = false
    /// Quick action settings. They carry over to the next file in this window and are never saved.
    @Published private(set) var quick = QuickActions() { didSet { quickBar.update(quick) } }
    var loop: Bool {
        get { quick.looping }
        set { quick.looping = newValue }   // read by the player when a file ends
    }
    private(set) var media: (NSView & MediaPlayer)?
    @Published private(set) var rows: RowsView?
    @Published private(set) var editor: EditorView?
    @Published private(set) var isEditing = false
    private let closeGuard = CloseGuard()
    private let quickBar = QuickBar()
    private let host = Host()

    private var window: NSWindow!
    private var content: NSView!
    private var shown: NSView?
    private var generation = 0

    static let barHeight: CGFloat = 28

    func makeWindow() {
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 960, height: 600),
                         styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                         backing: .buffered, defer: false)
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.backgroundColor = .black
        w.appearance = NSAppearance(named: .darkAqua)
        w.isReleasedWhenClosed = false
        w.setFrameAutosaveName("pry")
        w.delegate = closeGuard
        if w.frame.origin == .zero { w.center() }

        let root = DropView(frame: w.contentRect(forFrameRect: w.frame))
        root.onDrop = { [weak self] in self?.open($0) }
        root.wantsLayer = true
        root.layer?.backgroundColor = NSColor.black.cgColor
        let h = root.bounds.height
        content = NSView(frame: NSRect(x: 0, y: 0, width: root.bounds.width, height: h - Self.barHeight))
        content.autoresizingMask = [.width, .height]
        root.addSubview(content)

        // The bar: black, native window controls on the left, `convert` on the right.
        let bar = NSView(frame: NSRect(x: 0, y: h - Self.barHeight, width: root.bounds.width, height: Self.barHeight))
        bar.autoresizingMask = [.width, .minYMargin]
        let convert = NSButton(title: "convert", target: nil, action: nil)
        convert.isBordered = false
        convert.isEnabled = false   // v0.3
        convert.contentTintColor = .gray
        convert.font = .systemFont(ofSize: 12)
        convert.sizeToFit()
        convert.frame.origin = NSPoint(x: bar.bounds.width - convert.frame.width - 12,
                                       y: (Self.barHeight - convert.frame.height) / 2)
        convert.autoresizingMask = [.minXMargin]
        bar.addSubview(convert)
        // Quick actions, left of `convert` behind a thin divider. Spec: docs/quick-actions.md.
        quickBar.trailing = convert.frame.minX - 4
        quickBar.frame = NSRect(x: 0, y: 0, width: bar.bounds.width, height: Self.barHeight)
        quickBar.autoresizingMask = [.width]
        bar.addSubview(quickBar)
        root.addSubview(bar)

        w.contentView = root
        window = w
        showHint()
        w.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    /// Before anything that would drop unsaved edits or a clip being saved. True means go ahead.
    func confirmLeave() -> Bool {
        // A second request while a question is up is dropped, not asked on top of the first.
        guard !Ask.isUp else { return false }
        guard editor?.confirmLeave() ?? true else { return false }
        guard let media, media.savingClip else { return true }
        let alert = NSAlert()
        alert.messageText = "A clip is still being saved"
        alert.addButton(withTitle: "Keep Saving")
        alert.addButton(withTitle: "Discard Clip")
        // It may also finish while the question is up.
        if Ask.run(alert) == .alertSecondButtonReturn { media.cancelClip() }
        return !media.savingClip
    }

    func open(_ url: URL) {
        guard confirmLeave() else { return }
        editor?.lockForLeaving()
        media?.lockForLeaving()
        generation += 1
        let gen = generation
        self.url = url
        quickBar.show(.hidden)   // until the file's view is known
        window.title = url.lastPathComponent
        window.representedURL = url
        Bench.set("file", url.lastPathComponent)
        // Detection reads the header: off the main thread.
        DispatchQueue.global(qos: .userInitiated).async {
            let header: [UInt8]
            do {
                // Opening a pipe or a device would hang the thread until something writes to it.
                let type = try FileManager.default.attributesOfItem(atPath: url.resolvingSymlinksInPath().path)[.type] as? FileAttributeType
                guard type == .typeRegular else { throw CocoaError(.fileReadUnknown) }
                let fh = try FileHandle(forReadingFrom: url)
                header = [UInt8](try fh.read(upToCount: Detect.headerSize) ?? Data())
                try? fh.close()
            } catch {
                Bench.set("read_error", error.localizedDescription)
                DispatchQueue.main.async { if gen == self.generation { self.showError("Can't read this file.", url: nil) } }
                return
            }
            let kind = Detect.kind(header: header, ext: url.pathExtension)
            let engine = kind == .audio || kind == .video ? MediaEngine.load() : nil
            engine?.warmUp()
            // Text up to 10 MB opens in the editor; its bytes are read here, off the main thread.
            var file: (text: String, encoding: TextEncoding, disk: Data)?
            var binaryAfterAll = false
            var tooWide = false
            if kind == .text, TextFile.size(of: url) <= TextFile.maxEditBytes, let data = try? Data(contentsOf: url) {
                if TextFile.hasLine(over: TextFile.maxEditLine, in: data) { tooWide = true }
                else if let d = TextFile.decode(data) { file = (d.text, d.encoding, data) }
                // A text-looking start with NUL bytes further in is a binary file.
                else if data.contains(0), !header.starts(with: [0xFF, 0xFE]), !header.starts(with: [0xFE, 0xFF]) { binaryAfterAll = true }
            }
            let asHex = binaryAfterAll, longLines = tooWide
            DispatchQueue.main.async {
                guard gen == self.generation else { return }
                Bench.set("kind", kind.rawValue)
                switch kind {
                case .audio, .video:
                    Bench.watchAudio()
                    guard let engine else { return self.showError("The media engine is missing from this build.", url: url) }
                    self.host.onError = { self.playbackFailed(url, generation: gen) }
                    self.show(engine.make(url: url, audio: kind == .audio, host: self.host))
                case .text:
                    if let file { self.showEditor(url, file.text, file.encoding, file.disk) }
                    else if longLines { self.showBanner("Lines too long to edit, shown read-only.", url: url, hex: false) }
                    else { self.show(self.makeRows(url: url, hex: asHex)) }
                case .binary:
                    if let pdf = PDFViewer(url: url) {
                        self.show(pdf)
                        DispatchQueue.main.async { Bench.mark("rows_ms"); Bench.finish() }
                    } else if Self.quickLookable(url) { self.showPreview(url) }
                    else { self.showBanner("Unknown file type, shown as hex. \(Self.fileInfo(url))", url: url) }
                }
            }
        }
    }

    /// Replacing the player would cut off a clip it is saving, so the error waits for it.
    func playbackFailed(_ url: URL, generation gen: Int? = nil) {
        let gen = gen ?? generation
        guard gen == generation else { return }
        guard media?.savingClip != true else {
            return DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.playbackFailed(url, generation: gen) }
        }
        showError("Can't play this file.", url: url)
    }

    func showError(_ message: String, url: URL?) {
        Bench.set("error", message)
        showBanner(url.map { "\(message) \(Self.fileInfo($0))" } ?? message, url: url)
        if url == nil { Bench.finish() }
    }

    /// One line on top, and the file's bytes under it when it can be read.
    private func showBanner(_ message: String, url: URL?, hex: Bool = true) {
        let v = NSView()
        let label = NSTextField(labelWithString: message)
        label.textColor = .lightGray
        label.font = .systemFont(ofSize: 13)
        label.lineBreakMode = .byTruncatingTail
        v.addSubview(label)
        var rows: RowsView?
        if let url { rows = makeRows(url: url, hex: hex); v.addSubview(rows!) }
        show(v)
        if !hex { DispatchQueue.main.async { Bench.mark("rows_ms"); Bench.finish() } }
        let b = content.bounds, lh: CGFloat = 28
        label.frame = NSRect(x: 12, y: b.height - lh + 6, width: b.width - 24, height: 18)
        label.autoresizingMask = [.width, .minYMargin]
        rows?.frame = NSRect(x: 0, y: 0, width: b.width, height: b.height - lh)
        rows?.autoresizingMask = [.width, .height]
    }

    private func showEditor(_ url: URL, _ text: String, _ encoding: TextEncoding, _ disk: Data) {
        let e = EditorView(url: url, contents: text, encoding: encoding, disk: disk, zoom: quick.zoomValue)
        e.onChange = { [weak self, weak e] in
            guard let self, let e, e === self.editor else { return }
            self.isEditing = e.editing
            self.quickBar.show(.editor)
        }
        show(e)
        e.focus()
        // The text is drawn when this run loop pass ends.
        DispatchQueue.main.async { Bench.mark("rows_ms"); Bench.finish() }
    }

    /// Pictures, PDFs and documents have a preview built into macOS.
    private static func quickLookable(_ url: URL) -> Bool {
        guard let type = UTType(filenameExtension: url.pathExtension) else { return false }
        let kinds: [UTType] = [.image, .pdf, .compositeContent, .presentation, .spreadsheet, .threeDContent]
        return kinds.contains { type.conforms(to: $0) }
    }

    private func showPreview(_ url: URL) {
        guard let preview = QLPreviewView(frame: content.bounds, style: .normal) else {
            return showBanner("No preview, shown as hex. \(Self.fileInfo(url))", url: url)
        }
        preview.previewItem = url as NSURL
        show(preview)
        DispatchQueue.main.async { Bench.mark("rows_ms"); Bench.finish() }
    }

    private static func fileInfo(_ url: URL) -> String {
        let v = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
        var parts: [String] = []
        if let size = v?.fileSize { parts.append(ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file)) }
        if let date = v?.contentModificationDate { parts.append("changed \(date.formatted(date: .numeric, time: .omitted))") }
        return parts.joined(separator: ", ")
    }

    func show(_ v: NSView) {
        media?.stop()
        (shown as? QLPreviewView)?.close()
        shown?.removeFromSuperview()
        editor = v as? EditorView
        isEditing = false
        window.isDocumentEdited = false
        media = v as? NSView & MediaPlayer
        isMedia = media != nil
        rows = v as? RowsView ?? v.subviews.lazy.compactMap { $0 as? RowsView }.first
        let actions: QuickActions.Set
        if isMedia { actions = .media } else if editor != nil { actions = .editor } else if let rows { actions = rows.isHex ? .hex : .text } else { actions = .hidden }
        quickBar.show(actions)
        v.frame = content.bounds
        v.autoresizingMask = [.width, .height]
        content.addSubview(v)
        shown = v
        window.makeFirstResponder(v.subviews.first { $0 is RowsView } ?? v)
        editor?.focus()
    }

    private func showHint() {
        let hint = NSTextField(labelWithString: "Drop a file, or press ⌘O")
        hint.textColor = .gray
        hint.font = .systemFont(ofSize: 13)
        hint.sizeToFit()
        hint.frame.origin = NSPoint(x: (content.bounds.width - hint.frame.width) / 2,
                                    y: (content.bounds.height - hint.frame.height) / 2)
        hint.autoresizingMask = [.minXMargin, .maxXMargin, .minYMargin, .maxYMargin]
        content.addSubview(hint)
        shown = hint
    }

    private func makeRows(url: URL, hex: Bool) -> RowsView {
        RowsView(url: url, hex: hex, zoom: quick.zoomValue, hexWidth: quick.hexWidth)
    }

    // MARK: quick actions. Each applies on the spot; at the defaults nothing is sent.

    func toggleLoop() { quick.looping.toggle() }

    func stepSpeed(_ d: Int) { if quick.stepSpeed(d) { media?.setRate(quick.speedValue) } }
    func resetSpeed() { if quick.resetSpeed() { media?.setRate(quick.speedValue) } }

    func stepZoom(_ d: Int) { if quick.stepZoom(d) { rows?.zoom = quick.zoomValue; editor?.zoom = quick.zoomValue } }
    func resetZoom() { if quick.resetZoom() { rows?.zoom = quick.zoomValue; editor?.zoom = quick.zoomValue } }

    func setHexWidth(_ w: Int) {
        guard w != quick.hexWidth else { return }
        quick.hexWidth = w
        rows?.setHexWidth(w)
    }

    func openPanel() {
        let p = NSOpenPanel()
        p.canChooseDirectories = false
        if p.runModal() == .OK, let u = p.url { open(u) }
    }

    /// Next or previous file in the same folder, in Finder order.
    func step(_ delta: Int) {
        guard let url else { return }
        let gen = generation
        DispatchQueue.global(qos: .userInitiated).async {
            guard let next = TextFile.neighbor(of: url, delta) else { return }
            // Something else opened while the folder was being read: leave it up.
            DispatchQueue.main.async { if gen == self.generation { self.open(next) } }
        }
    }
}

/// libPryMedia (VLCKit and the waveform), loaded the first time a media file opens.
enum MediaEngine {
    private static let lock = NSLock()
    private static var cached: MediaPlayer.Type?

    static func load() -> MediaPlayer.Type? {
        lock.lock(); defer { lock.unlock() }
        if let cached { return cached }
        let path = Bundle.main.bundleURL.appendingPathComponent("Contents/Frameworks/libPryMedia.dylib").path
        guard dlopen(path, RTLD_NOW) != nil else { return nil }
        cached = NSClassFromString("PryMediaView") as? MediaPlayer.Type
        return cached
    }
}

/// The app side of the media bridge.
final class Host: NSObject, MediaHost {
    var onError: (() -> Void)?
    var loop: Bool { Viewer.shared.loop }
    var rate: Float { Viewer.shared.quick.speedValue }
    func mediaFailed() { onError?() }
    var benchOn: Bool { Bench.on }
    func benchMark(_ key: String) { Bench.mark(key) }
    func benchSet(_ key: String, _ value: Any) { Bench.set(key, value) }
    func benchHas(_ key: String) -> Bool { Bench.has(key) }
    func benchFinish() { Bench.finish() }
}

/// The quick actions in the top bar: text only, grey at rest, white on hover.
/// Right-aligned against `trailing`, with a thin divider before `convert`.
final class QuickBar: NSView {
    var trailing: CGFloat = 0
    private var kind: QuickActions.Set = .hidden
    private var state = QuickActions()

    func show(_ s: QuickActions.Set) {
        kind = s
        rebuild()
    }

    func update(_ q: QuickActions) {
        guard q != state else { return }
        state = q
        rebuild()
    }

    private func rebuild() {
        subviews.forEach { $0.removeFromSuperview() }
        let v = Viewer.shared, q = state
        var items: [NSView] = []
        func gap(_ w: CGFloat) { items.append(NSView(frame: NSRect(x: 0, y: 0, width: w, height: 1))) }
        func zoom() {
            items += [Self.label("zoom"),
                      BarButton("−", enabled: q.canZoomOut) { v.stepZoom(-1) },
                      BarButton(QuickActions.zoomLabel(q.zoomValue)) { v.resetZoom() },
                      BarButton("+", enabled: q.canZoomIn) { v.stepZoom(1) }]
        }
        switch kind {
        case .hidden: return
        case .media:
            // Hollow or filled square with the word: never colour alone.
            items.append(BarButton(q.looping ? "■ loop" : "□ loop", lit: q.looping) { v.toggleLoop() })
            gap(10)
            items += [Self.label("speed"),
                      BarButton("−", enabled: q.canSlowDown) { v.stepSpeed(-1) },
                      BarButton(QuickActions.speedLabel(q.speedValue)) { v.resetSpeed() },
                      BarButton("+", enabled: q.canSpeedUp) { v.stepSpeed(1) }]
        case .text:
            zoom()
        case .editor:
            zoom()
            gap(10)
            if v.editor?.editing == true {
                items.append(BarButton("save", enabled: v.editor?.dirty == true) { v.editor?.save() })
            } else {
                items.append(BarButton("edit") { v.editor?.toggleEditing() })
            }
        case .hex:
            items.append(Self.label("bytes"))
            for w in QuickActions.hexWidths {
                items.append(BarButton("\(w)", lit: w == q.hexWidth) { v.setHexWidth(w) })
            }
            gap(10)
            zoom()
        }
        // Lay out right to left, ending at the divider.
        let h = bounds.height
        var x = trailing - 8
        let divider = NSView(frame: NSRect(x: x, y: (h - 14) / 2, width: 1, height: 14))
        divider.wantsLayer = true
        divider.layer?.backgroundColor = NSColor(white: 0.3, alpha: 1).cgColor
        divider.autoresizingMask = [.minXMargin]
        addSubview(divider)
        x -= 10
        for item in items.reversed() {
            (item as? NSControl)?.sizeToFit()
            x -= item.frame.width
            item.frame.origin = NSPoint(x: x, y: (h - item.frame.height) / 2)
            item.autoresizingMask = [.minXMargin]
            addSubview(item)
            x -= 2
        }
    }

    private static func label(_ s: String) -> NSTextField {
        let l = NSTextField(labelWithString: s + " ")
        l.font = .systemFont(ofSize: 12)
        l.textColor = NSColor(white: 0.45, alpha: 1)
        return l
    }
}

/// A text button in the bar. `lit` keeps it white (the current choice).
final class BarButton: NSButton {
    private let onClick: () -> Void
    private let lit: Bool
    private var hovering = false { didSet { tint() } }
    private var hoverArea: NSTrackingArea?

    init(_ title: String, enabled: Bool = true, lit: Bool = false, _ onClick: @escaping () -> Void) {
        self.onClick = onClick
        self.lit = lit
        super.init(frame: .zero)
        self.title = title
        isBordered = false
        font = .systemFont(ofSize: 12)
        isEnabled = enabled
        target = self
        action = #selector(clicked)
        setAccessibilityLabel(title)
        tint()
    }
    required init?(coder: NSCoder) { fatalError() }

    @objc private func clicked() { onClick() }

    private func tint() {
        contentTintColor = !isEnabled ? NSColor(white: 0.25, alpha: 1) : (lit || hovering) ? .white : .gray
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let hoverArea { removeTrackingArea(hoverArea) }
        hoverArea = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeAlways], owner: self)
        addTrackingArea(hoverArea!)
    }
    override func mouseEntered(with e: NSEvent) { hovering = true }
    override func mouseExited(with e: NSEvent) { hovering = false }
}

/// Root view that accepts dropped files.
final class DropView: NSView {
    var onDrop: ((URL) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draggingEntered(_ s: NSDraggingInfo) -> NSDragOperation { url(s) == nil ? [] : .copy }
    override func performDragOperation(_ s: NSDraggingInfo) -> Bool {
        guard let u = url(s) else { return false }
        onDrop?(u)
        return true
    }
    private func url(_ s: NSDraggingInfo) -> URL? {
        s.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])?.first as? URL
    }
}

/// `--bench`: prints one JSON line of timings (ms since process start) and exits.
enum Bench {
    static let on = CommandLine.arguments.contains("--bench")
    private static var values: [String: Any] = [:]
    private static var finished = false

    static func set(_ k: String, _ v: Any) { if on { values[k] = v } }

    static func mark(_ k: String) {
        guard on, values[k] == nil else { return }
        values[k] = sinceStart()
    }

    static func has(_ k: String) -> Bool { values[k] != nil }

    static func finishIfIdle() {
        guard on else { return }
        DispatchQueue.main.async { finish() }
    }

    static func finish() {
        guard on, !finished else { return }
        finished = true
        let json = (try? JSONSerialization.data(withJSONObject: values, options: [.sortedKeys])) ?? Data()
        let code: Int32 = values["error"] == nil ? 0 : 1
        FileHandle.standardOutput.write(json + Data("\n".utf8))
        // `--snapshot out.png`: the window's layers half a second later, once everything has drawn.
        // VLC's video surface is not included.
        guard let i = CommandLine.arguments.firstIndex(of: "--snapshot"), i + 1 < CommandLine.arguments.count else { exit(code) }
        let target = URL(fileURLWithPath: CommandLine.arguments[i + 1])
        // A forgotten output name would otherwise write a picture over the file to open.
        guard target.pathExtension.lowercased() == "png" else {
            FileHandle.standardError.write(Data("--snapshot needs a .png file name\n".utf8))
            exit(1)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            var saved = false
            if let w = NSApp.windows.first, let v = w.contentView, let layer = v.layer,
               let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(v.bounds.width * w.backingScaleFactor),
                                          pixelsHigh: Int(v.bounds.height * w.backingScaleFactor), bitsPerSample: 8,
                                          samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                                          bytesPerRow: 0, bitsPerPixel: 0),
               let ctx = NSGraphicsContext(bitmapImageRep: rep)?.cgContext {
                ctx.scaleBy(x: w.backingScaleFactor, y: w.backingScaleFactor)
                layer.render(in: ctx)
                saved = (try? rep.representation(using: .png, properties: [:])?.write(to: target, options: .atomic)) != nil
            }
            exit(saved ? code : 1)
        }
    }

    /// First audio = the moment Core Audio reports this process running audio output.
    /// VLC's own clock can lag the sound by a whole Ogg page, so it is not used for this.
    static func watchAudio() {
        guard on else { return }
        DispatchQueue.global(qos: .userInteractive).async {
            var a = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
                                               mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
            var pid = getpid(), obj = AudioObjectID(0), size = UInt32(MemoryLayout<AudioObjectID>.size)
            let deadline = Date().addingTimeInterval(10)
            while Date() < deadline {
                var running: UInt32 = 0, rsize = UInt32(4)
                a.mSelector = kAudioHardwarePropertyTranslatePIDToProcessObject
                if obj == 0 { AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &a, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &obj) }
                a.mSelector = kAudioProcessPropertyIsRunningOutput
                if obj != 0, AudioObjectGetPropertyData(obj, &a, 0, nil, &rsize, &running) == noErr, running != 0 {
                    let ms = sinceStart()
                    DispatchQueue.main.async { if values["first_audio_ms"] == nil { values["first_audio_ms"] = ms } }
                    return
                }
                usleep(1000)
            }
        }
    }

    static func armTimeout(_ seconds: Double = 15) {
        guard on else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { set("error", "timeout"); finish() }
    }

    /// Milliseconds since this process started, from the kernel's record of its start time.
    static func sinceStart() -> Int {
        var kp = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        sysctl(&mib, 4, &kp, &size, nil, 0)
        let t = kp.kp_proc.p_un.__p_starttime
        let start = Double(t.tv_sec) + Double(t.tv_usec) / 1e6
        return Int((Date().timeIntervalSince1970 - start) * 1000)
    }
}
