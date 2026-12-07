// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit
import VLCKit
import PryShared

/// Audio and video through VLCKit. Audio gets a waveform, decoded by the bundled ffmpeg
/// after playback has started.
@objc(PryMediaView) public final class MediaView: NSView, VLCMediaPlayerDelegate, MediaPlayer {
    private let host: MediaHost
    private let url: URL
    private let video = VLCVideoView()
    private let wave = WaveformView()
    private let player: VLCMediaPlayer
    private var decided = false
    private var peaksStarted = false
    private var ffmpeg: Process?
    private var stopped = false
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
        self.host = host
        host.benchMark("media_ms")
        player = VLCMediaPlayer(videoView: video)
        super.init(frame: .zero)
        for v in [video, wave] as [NSView] {
            v.frame = bounds
            v.autoresizingMask = [.width, .height]
            addSubview(v)
        }
        video.backColor = .black
        video.fillScreen = false
        video.isHidden = audio
        wave.isHidden = !audio
        wave.onSeek = { [weak self] f in self?.userSeeked = true; self?.player.position = Float(f) }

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

    // MARK: controls

    public func togglePlay() {
        if player.isPlaying { userPaused = true; player.pause(); return }
        userPaused = false
        if atEnd { restart() } else { player.play() }
    }
    public func jump(_ seconds: Int32) {
        userSeeked = true
        seconds < 0 ? player.jumpBackward(-seconds) : player.jumpForward(seconds)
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
    }

    // MARK: VLCMediaPlayerDelegate (main thread)

    public func mediaPlayerStateChanged(_ n: Notification) {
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
        let length = Double(player.media?.length.intValue ?? 0) / 1000
        let ran = playingSince.map { Date().timeIntervalSince($0) } ?? 0
        if !userSeeked && ((length > 0 && ran < length * 0.5) || (length <= 0 && !advanced)) {
            host.mediaFailed()
            return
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
        }
        let len = Int(player.media?.length.intValue ?? 0)
        if len > 0 { wave.durationMs = len }
        wave.position = Double(player.position)
        benchDoneIfReady()
    }

    /// Show video if the file turned out to have it, else the waveform.
    private func decide(video hasVideo: Bool) {
        decided = true
        if hasVideo { advanced = true }
        video.isHidden = !hasVideo
        wave.isHidden = hasVideo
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
            guard let self, let p = self.decodePeaks() else {
                DispatchQueue.main.async { self?.host.benchSet("peaks", "none"); self?.host.benchMark("peaks_ms"); self?.benchDoneIfReady() }
                return
            }
            try? FileManager.default.createDirectory(at: cache.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? p.values.withUnsafeBufferPointer { Data(buffer: $0) }.write(to: cache, options: .atomic)
            DispatchQueue.main.async { self.peaksDone(p, cached: false) }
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
    private func decodePeaks() -> Peaks? {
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
        DispatchQueue.main.sync { if stopped { p.terminate() } else { ffmpeg = p } }

        var peaks = Peaks()
        var carry = Data()
        var lastPush = Date()
        let fh = out.fileHandleForReading
        while let chunk = try? fh.read(upToCount: 1 << 16), !chunk.isEmpty {
            carry.append(chunk)
            let usable = carry.count / 4 * 4
            carry.prefix(usable).withUnsafeBytes { peaks.feed($0.bindMemory(to: Float.self)) }
            carry = carry.suffix(from: carry.startIndex + usable)
            if Date().timeIntervalSince(lastPush) > 0.1 {
                lastPush = Date()
                let snapshot = peaks
                DispatchQueue.main.async { [weak self] in self?.wave.peaks = snapshot }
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
