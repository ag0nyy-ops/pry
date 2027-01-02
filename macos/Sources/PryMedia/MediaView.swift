// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import VLCKit
import PryShared

/// Audio and video through VLCKit. Audio gets a waveform, decoded by the bundled ffmpeg
/// after playback has started.
@objc(PryMediaView) public final class MediaView: NSView, VLCMediaPlayerDelegate, MediaPlayer {
    private let host: MediaHost
    private let url: URL
    private let audioOnly: Bool
    private let video = VLCVideoView()
    private let wave = WaveformView()
    private let timeline = TimelineView()
    private var chop: Process?
    private var chopTmp: URL?
    private let player: VLCMediaPlayer
    private var decided = false
    private var peaksStarted = false
    private var ffmpeg: Process?
    private var stopped = false
    private var leaving = false
    private var playingSince: Date?
    private var advanced = false      // VLC's clock moved or video showed
    private var userPaused = false, userSeeked = false, atEnd = false

    /// Starts libvlc off the main thread while the window is already up.
    public static func warmUp() { _ = VLCLibrary.shared() }

    public static func make(url: URL, audio: Bool, host: MediaHost) -> NSView {
        MediaView(url: url, audio: audio, host: host)
    }

    init(url: URL, audio: Bool, host: MediaHost) {
        self.url = url
        audioOnly = audio
        self.host = host
        host.benchMark("media_ms")
        player = VLCMediaPlayer(videoView: video)
        super.init(frame: .zero)
        for v in [video, wave, timeline] as [NSView] { addSubview(v) }
        video.backColor = .black
        video.fillScreen = false
        video.isHidden = audio
        wave.isHidden = !audio
        wave.onSeek = { [weak self] f in self?.seek(f) }
        timeline.onSeek = { [weak self] f in self?.seek(f) }
        timeline.onToggle = { [weak self] in self?.togglePlay() }
        timeline.onSave = { [weak self] start, end, exact in self?.cut(start: start, end: end, exact: exact) }

        player.delegate = self
        let media = VLCMedia(url: url)
        media.addOptions(["file-caching": 50])   // VLC's default 300 ms buffer delays first audio
        player.media = media
        // At 1x nothing is sent, so first audio is untouched.
        if host.rate != 1 { player.rate = host.rate }
        player.play()
        if audio { decide(video: false) }
    }
    required init?(coder: NSCoder) { fatalError() }

    public override func setFrameSize(_ s: NSSize) {
        super.setFrameSize(s)
        needsLayout = true
    }

    public override func layout() {
        super.layout()
        let h = TimelineView.height
        timeline.frame = NSRect(x: 0, y: 0, width: bounds.width, height: h)
        video.frame = NSRect(x: 0, y: h, width: bounds.width, height: max(0, bounds.height - h))
        wave.frame = video.frame
    }

    // MARK: controls

    public func togglePlay() {
        if player.isPlaying { userPaused = true; timeline.playing = false; player.pause(); return }
        userPaused = false
        timeline.playing = true
        if atEnd { restart() } else { player.play() }
    }
    public func jump(_ seconds: Int32) {
        // After the end, going back starts the file again at that point.
        if atEnd {
            if seconds < 0, timeline.duration > 0 { seek(max(0, (timeline.duration + Double(seconds)) / timeline.duration)) }
            return
        }
        userSeeked = true
        seconds < 0 ? player.jumpBackward(-seconds) : player.jumpForward(seconds)
    }
    private func seek(_ fraction: Double) {
        userSeeked = true
        wave.position = fraction
        timeline.position = fraction * timeline.duration
        if atEnd {
            restart()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in self?.player.position = Float(fraction) }
        } else {
            player.position = Float(fraction)
        }
    }
    public func markIn() { timeline.markStart() }
    public func markOut() { timeline.markEnd() }
    public func saveClip() { timeline.saveClip() }
    public var savingClip: Bool { timeline.busy }
    public func lockForLeaving() { leaving = true }
    public func cancelClip() {
        stopped = true   // the worker won't try the next container
        if let p = chop, p.isRunning {
            kill(p.processIdentifier, SIGKILL)
            p.waitUntilExit()
        }
        if let t = chopTmp { try? FileManager.default.removeItem(at: t) }
        chop = nil
        chopTmp = nil
        timeline.busy = false
        timeline.note = "clip discarded"
    }
    private func restart() {
        atEnd = false
        playingSince = nil
        player.stop()
        if host.rate != 1 { player.rate = host.rate }
        player.play()
    }
    public func setRate(_ rate: Float) { player.rate = rate }
    public func volume(_ delta: Int32) { player.audio?.volume = max(0, min(200, (player.audio?.volume ?? 100) + delta)) }

    public func stop() {
        stopped = true
        player.delegate = nil
        player.stop()
        ffmpeg?.terminate()
        chop?.terminate()
    }

    // MARK: VLCMediaPlayerDelegate (main thread)

    public func mediaPlayerStateChanged(_ n: Notification) {
        timeline.playing = player.state == .playing || player.state == .buffering || player.state == .opening
        if player.state == .playing {
            playingSince = playingSince ?? Date()
            host.benchMark("playing_ms")
            // Give the audio output a head start, then decode peaks.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
                if let self, self.decided, self.video.isHidden, !self.stopped { self.startPeaks() }
            }
        }
        switch player.state {
        case .error: host.mediaFailed()
        // VLCKit plays with --play-and-pause: the end of a file arrives as a pause.
        case .paused where !userPaused, .ended: reachedEnd()
        default: break
        }
    }

    /// VLC has no "can't decode" event: a file that ends long before its length,
    /// or ends without ever showing time or video, did not play.
    private func reachedEnd() {
        atEnd = true
        // A raw video stream (.m2v) has no clock, so only the decoder says it played.
        let decoded = (player.media?.numberOfDecodedVideoBlocks ?? 0) > 0
        if decoded { advanced = true }
        let length = Double(player.media?.length.intValue ?? 0) / 1000
        // Media time, so playing at 2x isn't taken for ending early.
        let ran = (playingSince.map { Date().timeIntervalSince($0) } ?? 0) * Double(max(1, player.rate))
        // A damaged or half-downloaded file that did play keeps its player.
        let played = (player.media?.numberOfPlayedAudioBuffers ?? 0) > 0 || (player.media?.numberOfDisplayedPictures ?? 0) > 0
        if !userSeeked && !played && ((length > 0 && ran < length * 0.5) || (length <= 0 && !advanced)) {
            host.mediaFailed()
            return
        }
        // A clip under a second can end before a time report has decided what it is.
        if !decided {
            decide(video: player.hasVideoOut || decoded)
            startPeaks()
            benchDoneIfReady()
        }
        if host.loop { restart() }
    }

    public func mediaPlayerTimeChanged(_ n: Notification) {
        let ms = Int(player.time.intValue)
        if ms > 0 {
            advanced = true
            host.benchMark("vlc_time_ms")
            if decided && video.isHidden { startPeaks() }   // playback first, then peaks
        }
        if !decided {
            if player.hasVideoOut { decide(video: true) } else if ms > 1000 { decide(video: false) }
        } else if !audioOnly && video.isHidden && player.hasVideoOut {
            decide(video: true)   // the picture started after the sound did
        }
        let len = Int(player.media?.length.intValue ?? 0)
        if len > 0 { wave.durationMs = len; timeline.duration = Double(len) / 1000 }
        wave.position = Double(player.position)
        timeline.position = Double(ms) / 1000
        benchDoneIfReady()
    }

    /// Show video if the file turned out to have it, else the waveform.
    private func decide(video hasVideo: Bool) {
        decided = true
        if hasVideo { advanced = true }
        video.isHidden = !hasVideo
        wave.isHidden = hasVideo
        timeline.hasVideo = hasVideo
        host.benchSet("video", hasVideo)
        if hasVideo { host.benchSet("subtitle_tracks", Int(player.numberOfSubtitlesTracks)) }
        if hasVideo { host.benchMark("first_frame_ms") } else if player.time.intValue > 0 { startPeaks() }
    }

    private func benchDoneIfReady() {
        guard host.benchOn, decided else { return }
        if host.benchHas("first_frame_ms") {
            // Give the audio a second to show up; video-only files finish then.
            if host.benchHas("first_audio_ms") { host.benchFinish() }
            else { DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.host.benchFinish() } }
        } else if host.benchHas("peaks_ms") && (host.benchHas("vlc_time_ms") || host.benchHas("first_audio_ms")) {
            host.benchFinish()
        }
    }

    // MARK: chop

    /// Saves start..end as "name clip.ext" next to the file. The source is only
    /// read. If its container can't take a stream copy, the clip goes into mkv.
    private func cut(start: Double, end: Double, exact: Bool) {
        guard !leaving else { return }
        let exe = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/ffmpeg")
        guard FileManager.default.isExecutableFile(atPath: exe.path) else { timeline.note = "ffmpeg is missing from this build"; return }
        let source = url, dir = source.deletingLastPathComponent()
        let stem = Clip.stem(for: source)
        let ext = exact ? "mp4" : (source.pathExtension.isEmpty ? "mkv" : source.pathExtension)
        timeline.busy = true
        timeline.saved = nil
        timeline.note = "saving clip…"
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            var failure = ""
            var result: URL?
            let tries = !exact && ext.lowercased() != "mkv" ? [ext, "mkv"] : [ext]
            for ext in tries {
                // The temp name ends in the real extension: that's how ffmpeg picks the container.
                let tmp = dir.appendingPathComponent(".\(stem).pry-\(UUID().uuidString.prefix(8)).part.\(ext)")
                try? FileManager.default.removeItem(at: tmp)
                let p = Process()
                p.executableURL = exe
                p.arguments = Clip.arguments(input: source, output: tmp, start: start, length: end - start, exact: exact)   // never a shell string
                let err = Pipe()
                p.standardError = err
                p.standardOutput = FileHandle.nullDevice
                do { try p.run() } catch { failure = error.localizedDescription; break }
                DispatchQueue.main.sync {
                    if let self, !self.stopped { self.chop = p; self.chopTmp = tmp } else { p.terminate() }
                }
                let said = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                p.waitUntilExit()
                if p.terminationStatus == 0 {
                    let out = Clip.unusedURL(in: dir, stem: stem, ext: ext)
                    do { try FileManager.default.moveItem(at: tmp, to: out); result = out } catch { failure = error.localizedDescription }
                } else if failure.isEmpty {
                    failure = said.split(separator: "\n").last.map(String.init) ?? "ffmpeg stopped"
                }
                try? FileManager.default.removeItem(at: tmp)
                if result != nil { break }
                if DispatchQueue.main.sync(execute: { self?.stopped != false }) { return }
            }
            DispatchQueue.main.async {
                guard let self else { return }
                self.timeline.busy = false
                self.timeline.saved = result
                self.timeline.note = result.map { "saved \($0.lastPathComponent)" } ?? "couldn't save the clip: \(failure)"
            }
        }
    }

    // MARK: waveform peaks

    private func startPeaks() {
        guard !peaksStarted else { return }
        peaksStarted = true
        let url = url
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let attrs = try? FileManager.default.attributesOfItem(atPath: url.path)
            let key = Peaks.cacheKey(path: url.path, size: (attrs?[.size] as? UInt64) ?? 0,
                                     mtime: (attrs?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0)
            let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("io.github.ag0nyy-ops.pry/peaks/\(key).f32")
            if let d = try? Data(contentsOf: cache) {
                let values = d.withUnsafeBytes { Array($0.bindMemory(to: Float.self)) }
                DispatchQueue.main.async { self?.peaksDone(Peaks(values: values), cached: true) }
                return
            }
            guard let p = MediaView.decodePeaks(url: url, for: { [weak self] in self }) else {
                DispatchQueue.main.async { self?.host.benchSet("peaks", "none"); self?.host.benchMark("peaks_ms"); self?.benchDoneIfReady() }
                return
            }
            try? FileManager.default.createDirectory(at: cache.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? p.values.withUnsafeBufferPointer { Data(buffer: $0) }.write(to: cache, options: .atomic)
            DispatchQueue.main.async { self?.peaksDone(p, cached: false) }
        }
    }

    private func peaksDone(_ p: Peaks, cached: Bool) {
        wave.peaks = p
        host.benchSet("peaks", cached ? "cached" : "decoded")
        host.benchMark("peaks_ms")
        benchDoneIfReady()
    }

    /// Streams mono f32 PCM out of ffmpeg and buckets it, pushing partial peaks
    /// to the view as they come in. Nil if ffmpeg is missing or fails.
    /// `view` is only asked on the main thread.
    private static func decodePeaks(url: URL, for view: @escaping () -> MediaView?) -> Peaks? {
        let exe = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/ffmpeg")
        guard FileManager.default.isExecutableFile(atPath: exe.path) else { return nil }
        let p = Process()
        p.executableURL = exe
        // Argument array, never a shell string.
        p.arguments = ["-nostdin", "-v", "error", "-i", url.path, "-vn", "-sn", "-dn",
                       "-ac", "1", "-ar", String(Peaks.sampleRate), "-f", "f32le", "pipe:1"]
        let out = Pipe()
        p.standardOutput = out
        p.standardError = FileHandle.nullDevice
        do { try p.run() } catch { return nil }
        DispatchQueue.main.sync { if let v = view(), !v.stopped { v.ffmpeg = p } else { p.terminate() } }

        var peaks = Peaks()
        var carry = Data()
        var lastPush = Date()
        let fh = out.fileHandleForReading
        while let chunk = try? fh.read(upToCount: 1 << 16), !chunk.isEmpty {
            carry.append(chunk)
            let usable = carry.count / 4 * 4
            carry.prefix(usable).withUnsafeBytes { peaks.feed($0.bindMemory(to: Float.self)) }
            carry = Data(carry.suffix(from: carry.startIndex + usable))   // a slice would keep every byte decoded so far
            if Date().timeIntervalSince(lastPush) > 0.1 {
                lastPush = Date()
                let snapshot = peaks
                DispatchQueue.main.async { view()?.wave.peaks = snapshot }
            }
        }
        p.waitUntilExit()
        peaks.finish()
        return p.terminationStatus == 0 && peaks.count > 0 ? peaks : nil
    }
}

/// White waveform on black. Played part white, the rest grey. Click or drag to seek.
final class WaveformView: NSView {
    var peaks = Peaks() { didSet { columns = nil; needsDisplay = true } }
    var durationMs = 0 { didSet { if durationMs != oldValue { columns = nil; needsDisplay = true } } }
    var position = 0.0 { didSet { if position != oldValue { needsDisplay = true } } }
    var onSeek: ((Double) -> Void)?
    private var columns: [(Float, Float)?]?

    override var isOpaque: Bool { true }

    override func setFrameSize(_ s: NSSize) {
        super.setFrameSize(s)
        columns = nil
    }

    override func draw(_ dirty: NSRect) {
        NSColor.black.setFill()
        bounds.fill()
        let w = Int(bounds.width)
        guard w > 0 else { return }
        if columns == nil {
            let total = durationMs > 0 ? Int(Double(durationMs) / 1000 * Peaks.bucketsPerSecond) : peaks.count
            columns = peaks.columns(w, totalBuckets: total)
        }
        let mid = bounds.midY, amp = bounds.height * 0.42
        let path = NSBezierPath()
        for (x, c) in columns!.enumerated() {
            guard let (lo, hi) = c else { continue }
            path.appendRect(NSRect(x: CGFloat(x), y: mid + CGFloat(lo) * amp, width: 1, height: max(1, CGFloat(hi - lo) * amp)))
        }
        let split = bounds.width * position
        NSGraphicsContext.saveGraphicsState()
        NSRect(x: 0, y: 0, width: split, height: bounds.height).clip()
        NSColor.white.setFill(); path.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSGraphicsContext.saveGraphicsState()
        NSRect(x: split, y: 0, width: bounds.width - split, height: bounds.height).clip()
        NSColor(white: 0.4, alpha: 1).setFill(); path.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSColor.white.setFill()
        NSRect(x: split, y: 0, width: 1, height: bounds.height).fill()
    }

    override func mouseDown(with e: NSEvent) { seek(e) }
    override func mouseDragged(with e: NSEvent) { seek(e) }
    private func seek(_ e: NSEvent) {
        let x = convert(e.locationInWindow, from: nil).x
        onSeek?(max(0, min(1, Double(x / bounds.width))))
    }
}
