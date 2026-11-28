// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import AppKit

// The app and libPryMedia each get a copy of these. Objective-C protocols are
// matched by name at runtime, so the copies count as one.

/// What the media view needs from the app.
@objc(PryMediaHost) public protocol MediaHost: AnyObject {
    var loop: Bool { get }
    func mediaFailed()
    var benchOn: Bool { get }
    func benchMark(_ key: String)
    func benchSet(_ key: String, _ value: Any)
    func benchHas(_ key: String) -> Bool
    func benchFinish()
}

/// The media view inside libPryMedia.
@objc(PryMediaPlayer) public protocol MediaPlayer: AnyObject {
    static func warmUp()
    static func make(url: URL, audio: Bool, host: MediaHost) -> NSView
    func togglePlay()
    func jump(_ seconds: Int32)
    func volume(_ delta: Int32)
    func stop()
}
