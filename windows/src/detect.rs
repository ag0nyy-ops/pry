// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! File type detection: magic bytes first, extension second.

/// How pry should show a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Audio or video, handed to libmpv. `audio_hint` is only a hint; the
    /// real decision (waveform or video) is made once mpv has the tracks.
    Media { audio_hint: bool },
    /// A page for the HTML viewer: html, htm, xhtml, svg, mht, mhtml.
    Html,
    /// A picture for the image viewer (v0.4).
    Image,
    /// Decodes as text.
    Text,
    /// Known binary format that this version can't render yet.
    Binary,
    /// Unknown binary.
    Unknown,
}

/// Result of detection, with a short name for error and hex headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detected {
    pub kind: Kind,
    pub name: &'static str,
}

/// How many leading bytes `detect` wants. Mod files keep their tag at 1080.
pub const HEAD_LEN: usize = 64 * 1024;

const fn d(kind: Kind, name: &'static str) -> Option<Detected> {
    Some(Detected { kind, name })
}
const AUDIO: Kind = Kind::Media { audio_hint: true };
const VIDEO: Kind = Kind::Media { audio_hint: false };

pub fn detect(head: &[u8], ext: &str) -> Detected {
    let ext = ext.to_ascii_lowercase();
    // A source file that starts with "BM", "ID3" or "MZ" is still source.
    if is_code_ext(&ext) && !head.is_empty() && looks_like_text(head) {
        return Detected { kind: Kind::Text, name: "text" };
    }
    if let Some(found) = by_magic(head) {
        return as_image(found);
    }
    if let Some(found) = image_by_signature(head, &ext) {
        return found;
    }
    if looks_like_text(head) {
        if crate::html::is_page(head, &ext) {
            return Detected { kind: Kind::Html, name: "page" };
        }
        return Detected { kind: Kind::Text, name: "text" };
    }
    if let Some(found) = by_extension(&ext) {
        return found;
    }
    if crate::text::looks_like_legacy(head) {
        return Detected { kind: Kind::Text, name: "text" };
    }
    Detected { kind: Kind::Unknown, name: "binary" }
}

/// Extensions that are only ever source, config or plain text.
fn is_code_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "log" | "csv" | "tsv" | "json" | "jsonl" | "jsonc" | "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "env" | "properties"
            | "rs" | "swift" | "py" | "pyw" | "js" | "mjs" | "cjs" | "jsx" | "tsx" | "css" | "scss" | "java" | "kt" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs"
            | "go" | "rb" | "php" | "pl" | "lua" | "r" | "dart" | "zig" | "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "sql" | "diff" | "patch" | "lock"
            | "vue" | "svelte" | "gradle" | "cmake"
    )
}

fn at(head: &[u8], off: usize, sig: &[u8]) -> bool {
    head.len() >= off + sig.len() && &head[off..off + sig.len()] == sig
}

fn contains(head: &[u8], needle: &[u8]) -> bool {
    head.windows(needle.len()).any(|w| w == needle)
}

fn by_magic(h: &[u8]) -> Option<Detected> {
    // Containers that can hold video or audio. Peek for a video stream.
    if at(h, 0, b"OggS") {
        let video = contains(h, b"\x80theora") || contains(h, b"\x01video") || contains(h, b"BBCD");
        return if video { d(VIDEO, "ogg video") } else { d(AUDIO, "ogg") };
    }
    if at(h, 0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        let webm = contains(&h[..h.len().min(64)], b"webm");
        let video = contains(h, b"V_") && !contains(h, b"V_MJPEG\0");
        return match (webm, video) {
            (true, true) => d(VIDEO, "webm"),
            (true, false) => d(AUDIO, "webm audio"),
            (false, true) => d(VIDEO, "matroska"),
            (false, false) => d(AUDIO, "matroska audio"),
        };
    }
    if at(h, 4, b"ftyp") {
        let brand = h.get(8..12).unwrap_or(&[]);
        return match brand {
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"mif1" | b"msf1" => d(Kind::Binary, "heif image"),
            b"avif" | b"avis" => d(Kind::Binary, "avif image"),
            b"crx " => d(Kind::Binary, "canon raw"),
            b"M4A " | b"M4B " | b"M4P " | b"F4A " => d(AUDIO, "mp4 audio"),
            b"qt  " => d(VIDEO, "quicktime"),
            _ => d(VIDEO, "mp4"),
        };
    }
    if at(h, 0, b"RIFF") {
        return match h.get(8..12).unwrap_or(&[]) {
            b"WAVE" => d(AUDIO, "wav"),
            b"AVI " | b"AVIX" => d(VIDEO, "avi"),
            b"AMV " => d(VIDEO, "amv"),
            b"CDXA" => d(VIDEO, "video cd"),
            b"RMID" => d(AUDIO, "midi"),
            b"WEBP" => d(Kind::Binary, "webp image"),
            b"ACON" => d(Kind::Binary, "animated cursor"),
            _ => d(Kind::Binary, "riff"),
        };
    }
    if at(h, 0, b"RF64") || at(h, 0, b"BW64") {
        return d(AUDIO, "wav");
    }
    if at(h, 0, &[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11]) {
        return d(VIDEO, "asf");
    }
    if at(h, 0, &[0xB7, 0xD8, 0x00, 0x20, 0x37, 0x49, 0xDA, 0x11]) {
        return d(VIDEO, "wtv");
    }
    if at(h, 0, b"FLV\x01") {
        return d(VIDEO, "flv");
    }
    if at(h, 0, &[0, 0, 1, 0xBA]) {
        return d(VIDEO, "mpeg program stream");
    }
    if at(h, 0, &[0, 0, 1, 0xB3]) {
        return d(VIDEO, "mpeg video");
    }
    if is_mpeg_ts(h, 0, 188) || is_mpeg_ts(h, 4, 192) {
        return d(VIDEO, "mpeg transport stream");
    }
    if at(h, 0, &[0x06, 0x0E, 0x2B, 0x34]) {
        return d(VIDEO, "mxf");
    }
    if at(h, 0, b"nut/multimedia container") {
        return d(VIDEO, "nut");
    }
    if at(h, 0, b"DKIF") {
        return d(VIDEO, "ivf");
    }
    if at(h, 0, b"YUV4MPEG2") {
        return d(VIDEO, "y4m");
    }
    if at(h, 0, b"NSVf") || at(h, 0, b"NSVs") {
        return d(VIDEO, "nsv");
    }
    if at(h, 0, b".RMF") {
        return d(VIDEO, "realmedia");
    }

    // Audio only.
    let audio: &[(usize, &[u8], &str)] = &[
        (0, b"fLaC", "flac"),
        (0, b"ID3", "mp3"),
        (0, b"MThd", "midi"),
        (0, b".snd", "au"),
        (0, b"caff", "caf"),
        (0, b"wvpk", "wavpack"),
        (0, b"MAC ", "monkey's audio"),
        (0, b"TTA1", "tta"),
        (0, b"tBaK", "tak"),
        (0, b"MPCK", "musepack"),
        (0, b"MP+", "musepack"),
        (0, b"#!AMR", "amr"),
        (0, b".ra\xfd", "realaudio"),
        (0, b"DSD ", "dsf"),
        (0, b"FRM8", "dff"),
        (0, b"ajkg", "shorten"),
        (0, b"Creative Voice File", "voc"),
        (0, b"Extended Module:", "xm"),
        (44, b"SCRM", "s3m"),
        (0, b"IMPM", "impulse tracker"),
        (0, &[0x7F, 0xFE, 0x80, 0x01], "dts"),
        (0, &[0x64, 0x58, 0x20, 0x25], "dts-hd"),
        (0, &[0x0B, 0x77], "ac3"),
    ];
    for (off, sig, name) in audio {
        if at(h, *off, sig) {
            return d(AUDIO, name);
        }
    }
    if at(h, 0, b"FORM") && (at(h, 8, b"AIFF") || at(h, 8, b"AIFC")) {
        return d(AUDIO, "aiff");
    }
    for tag in [&b"M.K."[..], b"M!K!", b"FLT4", b"4CHN", b"6CHN", b"8CHN"] {
        if at(h, 1080, tag) {
            return d(AUDIO, "mod");
        }
    }
    if h.len() >= 2 && h[0] == 0xFF && (h[1] & 0xF6) == 0xF0 {
        return d(AUDIO, "aac adts");
    }
    if is_mpeg_audio_frame(h) {
        return d(AUDIO, "mp3");
    }

    // Common non-media binaries, so they never get sniffed as text.
    let other: &[(usize, &[u8], &str)] = &[
        (0, b"\x89PNG\r\n\x1a\n", "png image"),
        (0, &[0xFF, 0xD8, 0xFF], "jpeg image"),
        (0, b"GIF87a", "gif image"),
        (0, b"GIF89a", "gif image"),
        (0, b"BM", "bmp image"),
        (0, b"II*\0", "tiff image"),
        (0, b"MM\0*", "tiff image"),
        (0, b"%PDF-", "pdf"),
        (0, b"PK\x03\x04", "zip"),
        (0, b"PK\x05\x06", "zip"),
        (0, b"Rar!\x1a\x07", "rar"),
        (0, b"7z\xbc\xaf\x27\x1c", "7z"),
        (0, &[0x1F, 0x8B], "gzip"),
        (0, b"BZh", "bzip2"),
        (0, &[0xFD, b'7', b'z', b'X', b'Z', 0], "xz"),
        (0, &[0x28, 0xB5, 0x2F, 0xFD], "zstd"),
        (0, b"MSCF", "cab"),
        (257, b"ustar", "tar"),
        (0x8001, b"CD001", "iso"),
        (0, b"MZ", "windows executable"),
        (0, b"\x7fELF", "elf executable"),
        (0, &[0xCF, 0xFA, 0xED, 0xFE], "mach-o executable"),
        (0, &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1], "ole document"),
        (0, b"8BPS", "photoshop"),
        (0, b"SQLite format 3\0", "sqlite"),
        (0, b"glTF", "glb"),
        (0, b"BLENDER", "blend"),
        (0, b"qoif", "qoi image"),
        (0, &[0x76, 0x2F, 0x31, 0x01], "exr image"),
        (0, b"DDS ", "dds image"),
        (0, b"\0\0\x01\0", "ico"),
        (0, b"\xff\x0a", "jpeg xl"),
        (4, b"jP  ", "jpeg 2000"),
        (0, b"\0\0\0\x0cJXL ", "jpeg xl"),
    ];
    for (off, sig, name) in other {
        if at(h, *off, sig) {
            return d(Kind::Binary, name);
        }
    }
    None
}

fn is_mpeg_ts(h: &[u8], first: usize, stride: usize) -> bool {
    let packets = 4;
    if h.len() < first + stride * packets {
        return false;
    }
    (0..packets).all(|i| h[first + i * stride] == 0x47)
}

/// A bare MPEG audio frame header, checked strictly so random binaries
/// that start with 0xFF don't get sent to mpv.
fn is_mpeg_audio_frame(h: &[u8]) -> bool {
    // UTF-16 text (a .reg export) starts FF FE, which also reads as a frame.
    if h.len() >= 4 && h[0] == 0xFF && h[1] == 0xFE && h[3] == 0 {
        return false;
    }
    fn header_len(h: &[u8]) -> Option<usize> {
        if h.len() < 4 || h[0] != 0xFF || (h[1] & 0xE0) != 0xE0 {
            return None;
        }
        let version = (h[1] >> 3) & 3; // 0 = 2.5, 2 = 2, 3 = 1
        let layer = (h[1] >> 1) & 3; // 1 = III, 2 = II, 3 = I
        let bitrate = h[2] >> 4;
        let rate = (h[2] >> 2) & 3;
        if version == 1 || layer == 0 || bitrate == 0 || bitrate == 15 || rate == 3 {
            return None;
        }
        if layer != 1 {
            return Some(0); // valid, but no length math for layer I/II
        }
        let v1 = version == 3;
        let kbps: [u32; 15] = if v1 {
            [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
        };
        let base = [44100u32, 48000, 32000][rate as usize];
        let hz = match version {
            3 => base,
            2 => base / 2,
            _ => base / 4,
        };
        let pad = ((h[2] >> 1) & 1) as u32;
        let coef = if v1 { 144 } else { 72 };
        Some((coef * kbps[bitrate as usize] * 1000 / hz + pad) as usize)
    }
    match header_len(h) {
        Some(0) => true,
        // Layer III: require a second frame header right after the first.
        Some(n) => h.len() < n + 4 || header_len(&h[n..]).is_some(),
        None => false,
    }
}

/// Text if it is UTF-8 (or has a UTF-16 BOM) with almost no control bytes.
pub fn looks_like_text(head: &[u8]) -> bool {
    if head.is_empty() {
        return true;
    }
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let body = match std::str::from_utf8(head) {
        Ok(s) => s.as_bytes(),
        // Allow a multi-byte char cut off at the end of the sample.
        Err(e) if e.error_len().is_none() && head.len() - e.valid_up_to() < 4 => &head[..e.valid_up_to()],
        Err(_) => return false,
    };
    let bad = body
        .iter()
        .filter(|&&b| b == 0 || (b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0C | 0x1B)))
        .count();
    bad * 1000 <= body.len().max(1)
}

/// Known image formats go to the image viewer; the rest of Binary stays hex.
fn as_image(found: Detected) -> Detected {
    let image = found.name.ends_with(" image") || matches!(found.name, "jpeg xl" | "ico" | "canon raw" | "jpeg 2000");
    if found.kind == Kind::Binary && image {
        Detected { kind: Kind::Image, name: found.name }
    } else {
        found
    }
}

/// Images with no fixed magic, or magic that can look like text: binary
/// netpbm, Radiance hdr, targa and camera raw by extension.
fn image_by_signature(h: &[u8], ext: &str) -> Option<Detected> {
    if (at(h, 0, b"P4") || at(h, 0, b"P5") || at(h, 0, b"P6") || at(h, 0, b"P7"))
        && h.get(2).is_some_and(|c| c.is_ascii_whitespace())
    {
        return d(Kind::Image, "netpbm image");
    }
    if at(h, 0, b"#?RADIANCE") || at(h, 0, b"#?RGBE") {
        return d(Kind::Image, "radiance hdr image");
    }
    const RAW: &[&str] = &[
        "3fr", "ari", "arw", "bay", "cr2", "cr3", "crw", "dcr", "dng", "erf", "fff", "iiq", "k25", "kdc", "mef", "mos",
        "mrw", "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
    ];
    if RAW.contains(&ext) {
        return d(Kind::Image, "camera raw image");
    }
    if matches!(ext, "tga" | "icb" | "vda" | "vst") {
        return d(Kind::Image, "targa image");
    }
    None
}

fn by_extension(ext: &str) -> Option<Detected> {
    const AUDIO_EXT: &[&str] = &[
        "ogg", "oga", "opus", "spx", "mka", "weba", "wma", "ape", "wv", "tta", "tak", "mpc", "ac3", "eac3", "dts",
        "dtshd", "amr", "ra", "dsf", "dff", "shn", "voc", "mod", "xm", "s3m", "it", "mp3", "wav", "flac", "aac",
        "m4a", "m4b", "aif", "aiff", "caf", "au", "mid", "midi",
    ];
    const VIDEO_EXT: &[&str] = &[
        "mkv", "mk3d", "webm", "avi", "flv", "f4v", "wmv", "asf", "ogv", "ogm", "vob", "mpg", "mpeg", "m2v",
        "m2ts", "mts", "rm", "rmvb", "divx", "mxf", "nut", "ivf", "y4m", "dv", "wtv", "nsv", "amv", "mp4", "m4v",
        "mov", "3gp", "3g2",
    ];
    // "ts" is deliberately absent: a real transport stream is caught by its
    // sync bytes, and anything else named .ts is TypeScript or unknown.
    if AUDIO_EXT.contains(&ext) {
        return d(AUDIO, "audio (by extension)");
    }
    if VIDEO_EXT.contains(&ext) {
        return d(VIDEO, "video (by extension)");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(head: &[u8], ext: &str) -> Kind {
        detect(head, ext).kind
    }

    #[test]
    fn ogg_vorbis_is_audio_even_named_txt() {
        let mut h = b"OggS\0\x02".to_vec();
        h.extend_from_slice(&[0; 22]);
        h.extend_from_slice(b"\x01vorbis");
        assert_eq!(kind(&h, "txt"), AUDIO);
    }

    #[test]
    fn ogg_theora_is_video() {
        let mut h = b"OggS\0\x02".to_vec();
        h.extend_from_slice(&[0; 22]);
        h.extend_from_slice(b"\x80theora");
        assert_eq!(kind(&h, "ogg"), VIDEO);
    }

    #[test]
    fn matroska_and_webm() {
        let mut mkv = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x88];
        mkv.extend_from_slice(b"matroska");
        mkv.extend_from_slice(b"....V_MPEG4/ISO/AVC");
        assert_eq!(detect(&mkv, "bin").name, "matroska");
        let mut webm = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x84];
        webm.extend_from_slice(b"webm....V_VP9");
        assert_eq!(detect(&webm, "mkv").name, "webm");
        let mut mka = vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x82, 0x88];
        mka.extend_from_slice(b"matroska....A_OPUS");
        assert_eq!(kind(&mka, "mkv"), AUDIO);
    }

    #[test]
    fn mp4_family() {
        let mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0";
        assert_eq!(kind(mp4, "dat"), VIDEO);
        let m4a = b"\0\0\0\x20ftypM4A \0\0\x02\0";
        assert_eq!(kind(m4a, "mp4"), AUDIO);
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0";
        assert_eq!(kind(heic, "mp4"), Kind::Image);
    }

    #[test]
    fn riff_variants() {
        assert_eq!(kind(b"RIFF\0\0\0\0WAVEfmt ", "x"), AUDIO);
        assert_eq!(kind(b"RIFF\0\0\0\0AVI LIST", "x"), VIDEO);
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 ", "avi"), Kind::Image);
    }

    #[test]
    fn ts_is_video_by_sync_bytes() {
        let mut ts = vec![0u8; 188 * 5];
        for i in 0..5 {
            ts[i * 188] = 0x47;
        }
        assert_eq!(kind(&ts, "ts"), VIDEO);
        let mut m2ts = vec![0u8; 192 * 5];
        for i in 0..5 {
            m2ts[4 + i * 192] = 0x47;
        }
        assert_eq!(kind(&m2ts, "m2ts"), VIDEO);
    }

    #[test]
    fn ts_typescript_is_text() {
        let src = b"export const x: number = 1;\nfunction f(a: string) { return a; }\n";
        assert_eq!(kind(src, "ts"), Kind::Text);
    }

    #[test]
    fn ts_random_binary_is_not_media() {
        let bin: Vec<u8> = (0..2000u32).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(kind(&bin, "ts"), Kind::Unknown);
    }

    #[test]
    fn wrong_extension_still_detected() {
        assert_eq!(kind(b"fLaC\0\0\0\x22", "jpg"), AUDIO);
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n\0\0", "mp3"), Kind::Image);
        assert_eq!(kind(b"MZ\x90\0\x03\0\0\0", "txt"), Kind::Binary);
        assert_eq!(kind(b"%PDF-1.7\n", "mkv"), Kind::Binary);
    }

    #[test]
    fn mp3_frames() {
        // Two back to back 128 kbps 44.1 kHz layer III frames (417 bytes each).
        let mut mp3 = vec![0u8; 900];
        for off in [0, 417] {
            mp3[off..off + 4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        }
        assert_eq!(kind(&mp3, ""), AUDIO);
        // A lone 0xFF 0xFB header with garbage after it is not mp3.
        let mut junk = vec![0x11u8; 900];
        junk[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        assert_ne!(kind(&junk, ""), AUDIO);
        assert_eq!(kind(b"ID3\x04\0\0\0\0\0\0", "bin"), AUDIO);
    }

    #[test]
    fn mod_tag_at_1080() {
        let mut m = vec![0u8; 1100];
        m[1080..1084].copy_from_slice(b"M.K.");
        assert_eq!(kind(&m, ""), AUDIO);
    }

    #[test]
    fn text_detection() {
        assert!(looks_like_text(b"hello\nworld\t\r\n"));
        assert!(looks_like_text("caf\u{e9} \u{1F600}".as_bytes()));
        // UTF-8 cut mid-character at the end of the sample.
        let s = "ab\u{1F600}".as_bytes();
        assert!(looks_like_text(&s[..s.len() - 1]));
        assert!(looks_like_text(&[0xFF, 0xFE, b'h', 0]));
        assert!(!looks_like_text(&[0, 1, 2, 3, 4, 5]));
        assert!(!looks_like_text(&[0xC3, 0x28, b'a', b'b', b'c', b'd']));
        assert_eq!(kind(b"", "bin"), Kind::Text);
    }

    #[test]
    fn source_and_old_text_are_text() {
        assert_eq!(kind(b"BM notes for Monday\r\n", "txt"), Kind::Text);
        assert_eq!(kind(b"ID3 tags, explained\n", "md"), Kind::Text);
        assert_eq!(kind(b"\xFF\xFEW\x00i\x00n\x00", "reg"), Kind::Text);
        assert_eq!(kind(b"MZ_PATH=/x\n", "env"), Kind::Text);
        // Windows-1252, not UTF-8.
        assert_eq!(kind(b"caf\xE9 cr\xE8me\r\n", ""), Kind::Text);
    }

    #[test]
    fn extension_only_media_fallback() {
        let bin: Vec<u8> = (0..2000u32).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(kind(&bin, "WMA"), AUDIO);
        assert_eq!(kind(&bin, "dv"), VIDEO);
        assert_eq!(kind(&bin, "xyz"), Kind::Unknown);
    }
}
