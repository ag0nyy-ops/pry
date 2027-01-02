// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The HTML viewer (v0.2): html, htm, xhtml, svg, mht and mhtml, drawn by
//! WebView2 in a child window. Spec: docs/html-viewer.md.
//!
//! A page is a file, not a website, so it is shown and never run:
//! - JavaScript is switched off in WebView2's settings, and every response
//!   also carries a Content-Security-Policy with `script-src 'none'`.
//! - Nothing leaves the machine. Pages load from `http://pry.localhost/`,
//!   which pry answers itself from the file's own folder, and the CSP only
//!   allows that origin and `data:`, so remote images, fonts and trackers
//!   never load.
//! - Links out of the file aren't followed, new windows and downloads are
//!   refused.
//!
//! WebView2 (and its browser processes) only starts when an HTML file
//! opens, so every other file opens exactly as fast as before.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Extensions the viewer takes. Their content still has to look like text.
pub const EXTENSIONS: &[&str] = &["html", "htm", "xhtml", "svg", "mht", "mhtml"];

/// The origin pages load from. wry maps the custom protocol `pry` to it.
pub const ORIGIN: &str = "http://pry.localhost";

/// Sent with every response. `'self'` is `ORIGIN`.
pub const CSP: &str = "default-src 'none'; script-src 'none'; img-src 'self' data:; media-src 'self' data:; \
    style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self'; form-action 'none'; base-uri 'none'";

/// Lottie: scripts only from pry's origin (the pinned player and pry's starter),
/// the animation fetched as JSON data, images only as data: URIs.
pub const LOTTIE_CSP: &str = "default-src 'none'; script-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";

/// The CSP stops requests, but Chromium can still resolve a name and open a
/// connection ahead of one (a blocked iframe does). No host resolves, so there
/// is nothing to connect to; pry.localhost is answered before the network.
/// The first part is wry's default, which setting any argument replaces.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --host-resolver-rules=\"MAP * ~NOTFOUND\"";

const LOTTIE_PAGE: &str = "<!doctype html><meta charset=utf-8><style>html,body{margin:0;height:100%;overflow:hidden;background:#fff}#a{width:100%;height:100%}</style><div id=a></div><script src=/__pry/lottie.js></script><script src=/__pry/start.js></script>";

const LOTTIE_START: &str = "fetch('/__pry/anim.json').then(r=>r.json()).then(d=>lottie.loadAnimation({container:document.getElementById('a'),renderer:'svg',loop:true,autoplay:true,animationData:d}));";

/// Lottie JSON from a `.json` or `.lottie` (dotLottie zip) file, if that's
/// what it is: the keys every Lottie file has, at the top.
pub fn lottie_json(path: &Path, head: &[u8], ext: &str) -> Option<Vec<u8>> {
    let ext = ext.to_ascii_lowercase();
    let looks = |b: &[u8]| {
        let s = String::from_utf8_lossy(&b[..b.len().min(4096)]);
        s.trim_start().starts_with('{') && ["\"layers\"", "\"fr\"", "\"ip\"", "\"op\""].iter().all(|k| s.contains(k)) || (s.contains("\"v\"") && s.contains("\"layers\"") && s.contains("\"fr\""))
    };
    if ext == "json" && looks(head) {
        let md = std::fs::metadata(path).ok()?;
        return (md.len() <= 64 << 20).then(|| std::fs::read(path).ok()).flatten();
    }
    if ext == "lottie" {
        let mut z = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
        let name = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().and_then(|f| f.name().ok().map(|n| n.into_owned()))).find(|n| n.starts_with("animations/") && n.ends_with(".json"))?;
        let mut f = z.by_name(&name).ok()?;
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(&mut f, 64 << 20), &mut v).ok()?;
        return looks(&v).then_some(v);
    }
    None
}

/// A page showing SVG bytes as an image (svgz, v0.6): an `<img>` with a data
/// URI never runs the SVG's scripts or loads anything.
pub fn svg_page(svg: &[u8]) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><style>html,body{{margin:0;height:100%}}\
         body{{display:grid;place-items:center;background:#fff;\
         background-image:conic-gradient(#e6e6e6 25%,#fff 0 50%,#e6e6e6 0 75%,#fff 0);background-size:16px 16px}}\
         img{{max-width:100%;max-height:100vh}}</style><img src=\"data:image/svg+xml;base64,{}\" alt=\"\">",
        base64(svg)
    )
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}
/// Path of the page that wraps an SVG, so it gets a checkerboard behind it
/// and is drawn as an image (an `<img>` SVG never runs scripts or loads
/// anything, whatever the CSP says).
const SVG_WRAPPER: &str = "/__pry/svg";
/// MHTML parts that aren't same-origin with the page are served from here.
const MHT_PARTS: &str = "/__mht/";

/// Does this file open in the HTML viewer? `head` is the first bytes.
pub fn is_page(head: &[u8], ext: &str) -> bool {
    let ext = ext.to_ascii_lowercase();
    if EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }
    // No telling extension: sniff the start, like a browser would.
    let start = skip_bom_and_space(head);
    let lower: Vec<u8> = start.iter().take(64).map(u8::to_ascii_lowercase).collect();
    lower.starts_with(b"<!doctype html") || lower.starts_with(b"<html") || lower.starts_with(b"<svg") || is_mhtml(head)
}

fn skip_bom_and_space(b: &[u8]) -> &[u8] {
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    let n = b.iter().take_while(|c| c.is_ascii_whitespace()).count();
    &b[n..]
}

/// MHTML starts with mail-style headers and is `multipart/related`.
pub fn is_mhtml(head: &[u8]) -> bool {
    let top = &head[..head.len().min(4096)];
    let lower: Vec<u8> = top.iter().map(u8::to_ascii_lowercase).collect();
    let starts_like_mail = [&b"from:"[..], b"mime-version:", b"subject:", b"date:", b"content-type:", b"snapshot-content-location:"]
        .iter()
        .any(|p| lower.starts_with(p));
    starts_like_mail && contains(&lower, b"multipart/related")
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Content type for a file served from disk, by extension.
pub fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" => "application/xhtml+xml",
        "svg" => "image/svg+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" => "text/plain",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogg" | "oga" => "audio/ogg",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

/// Percent-decodes a URL path. Invalid escapes are kept as they are.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Percent-encodes one path segment (a file name).
pub fn percent_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What a request gets back: status, content type, body.
#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Reply {
    fn ok(content_type: impl Into<String>, body: Vec<u8>) -> Reply {
        Reply { status: 200, content_type: content_type.into(), body }
    }

    fn not_found() -> Reply {
        Reply { status: 404, content_type: "text/plain".into(), body: Vec::new() }
    }
}

/// Where a page's files come from.
pub enum Site {
    /// A page on disk. Requests are answered from its folder and below,
    /// never above it.
    Folder { root: PathBuf, page: String, svg: bool },
    /// An MHTML archive: everything comes out of the one file.
    Archive(Arc<Mhtml>),
    /// A document converted by pry (v0.5): `/` is the HTML; any other path
    /// is read from inside `zip` (pictures, epub chapters and styles).
    Generated { html: String, zip: Option<PathBuf> },
    /// A Lottie animation (v0.6): pry's wrapper page, the pinned lottie-web
    /// `light` player (no expressions, no eval) and the animation as data.
    Lottie { json: Vec<u8>, player: PathBuf },
}

impl Site {
    pub fn for_file(path: &Path, mhtml: Option<Arc<Mhtml>>) -> Site {
        if let Some(m) = mhtml {
            return Site::Archive(m);
        }
        let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let page = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let svg = page.to_ascii_lowercase().ends_with(".svg");
        Site::Folder { root, page, svg }
    }

    /// The URL the webview opens first.
    pub fn start_url(&self) -> String {
        match self {
            Site::Folder { svg: true, .. } => format!("{ORIGIN}{SVG_WRAPPER}"),
            Site::Folder { page, .. } => format!("{ORIGIN}/{}", percent_encode_segment(page)),
            Site::Archive(m) => format!("{ORIGIN}{}", m.main_path()),
            Site::Generated { .. } | Site::Lottie { .. } => format!("{ORIGIN}/"),
        }
    }

    /// The Content-Security-Policy for this site. Only the Lottie wrapper runs
    /// a script, and only pry's own two files from pry's own origin.
    pub fn csp(&self) -> &'static str {
        match self {
            Site::Lottie { .. } => LOTTIE_CSP,
            _ => CSP,
        }
    }

    pub fn allows_scripts(&self) -> bool {
        matches!(self, Site::Lottie { .. })
    }

    /// Answers one request. `path_and_query` is still percent-encoded.
    pub fn reply(&self, path_and_query: &str) -> Reply {
        match self {
            Site::Folder { root, page, svg } => {
                let path = path_and_query.split(['?', '#']).next().unwrap_or("");
                if *svg && path == SVG_WRAPPER {
                    return Reply::ok("text/html; charset=utf-8", svg_wrapper(page).into_bytes());
                }
                let rel = percent_decode(path.trim_start_matches('/'));
                match crate::safepath::safe_join(root, &rel) {
                    Ok(file) => match std::fs::read(&file) {
                        Ok(bytes) => Reply::ok(content_type(&rel), bytes),
                        Err(_) => Reply::not_found(),
                    },
                    Err(_) => Reply::not_found(),
                }
            }
            Site::Archive(m) => m.reply(path_and_query),
            Site::Lottie { json, player } => match path_and_query.split(['?', '#']).next().unwrap_or("") {
                "/" => Reply::ok("text/html; charset=utf-8", LOTTIE_PAGE.as_bytes().to_vec()),
                "/__pry/lottie.js" => match std::fs::read(player) {
                    Ok(js) => Reply::ok("text/javascript", js),
                    Err(_) => Reply::not_found(),
                },
                "/__pry/start.js" => Reply::ok("text/javascript", LOTTIE_START.as_bytes().to_vec()),
                "/__pry/anim.json" => Reply::ok("application/json", json.clone()),
                _ => Reply::not_found(),
            },
            Site::Generated { html, zip } => {
                let path = path_and_query.split(['?', '#']).next().unwrap_or("");
                if path == "/" || path.is_empty() {
                    return Reply::ok("text/html; charset=utf-8", html.clone().into_bytes());
                }
                let name = percent_decode(path.trim_start_matches('/'));
                let Some(zip) = zip else { return Reply::not_found() };
                let read = || -> Option<Vec<u8>> {
                    let mut z = zip::ZipArchive::new(std::fs::File::open(zip).ok()?).ok()?;
                    let f = z.by_name(&name).ok()?;
                    crate::safepath::read_capped(f).ok()
                };
                match read() {
                    Some(v) => Reply::ok(content_type(&name), v),
                    None => Reply::not_found(),
                }
            }
        }
    }
}

fn svg_wrapper(page: &str) -> String {
    let src = percent_encode_segment(page);
    // Light checkerboard: transparent parts show, dark and light art both read.
    format!(
        "<!doctype html><meta charset=utf-8><style>html,body{{margin:0;height:100%}}\
         body{{display:grid;place-items:center;background:#fff;\
         background-image:conic-gradient(#e6e6e6 25%,#fff 0 50%,#e6e6e6 0 75%,#fff 0);background-size:16px 16px}}\
         img{{max-width:100%;max-height:100vh}}</style><img src=\"/{src}\" alt=\"\">"
    )
}

// ---------------------------------------------------------------------------
// MHTML

/// One part of an MHTML archive.
#[derive(Debug, Clone)]
pub struct Part {
    pub content_type: String,
    pub location: Option<String>,
    pub cid: Option<String>,
    pub body: Vec<u8>,
}

/// A parsed MHTML archive. Part 0 is the page.
#[derive(Debug)]
pub struct Mhtml {
    pub parts: Vec<Part>,
    /// Same-origin parts by "path?query", so relative links resolve.
    by_path: HashMap<String, usize>,
    main_path: String,
}

impl Mhtml {
    pub fn parse(bytes: &[u8]) -> Option<Mhtml> {
        let (head, body) = split_headers(bytes)?;
        let headers = parse_headers(head);
        let ctype = header(&headers, "content-type")?;
        if !ctype.to_ascii_lowercase().starts_with("multipart/") {
            return None;
        }
        let boundary = param(ctype, "boundary")?;
        let delim = format!("--{boundary}");
        let mut parts = Vec::new();
        for chunk in split_on(body, delim.as_bytes()).into_iter().skip(1) {
            // "--" right after the delimiter ends the archive.
            if chunk.starts_with(b"--") {
                break;
            }
            let chunk = trim_leading_newline(chunk);
            let Some((ph, pb)) = split_headers(chunk) else { continue };
            let ph = parse_headers(ph);
            let encoding = header(&ph, "content-transfer-encoding").unwrap_or("").to_ascii_lowercase();
            let pb = trim_trailing_newline(pb);
            let body = match encoding.as_str() {
                "base64" => decode_base64(pb),
                "quoted-printable" => decode_quoted_printable(pb),
                _ => pb.to_vec(),
            };
            parts.push(Part {
                content_type: header(&ph, "content-type").unwrap_or("application/octet-stream").to_string(),
                location: header(&ph, "content-location").map(str::to_string),
                cid: header(&ph, "content-id").map(|c| c.trim_matches(['<', '>']).to_string()),
                body,
            });
        }
        if parts.is_empty() {
            return None;
        }
        // The page is the first html part (the spec says the first part,
        // but some savers put a stylesheet first).
        if let Some(i) = parts.iter().position(|p| p.content_type.to_ascii_lowercase().starts_with("text/html")) {
            parts.swap(0, i);
        }
        let main_loc = parts[0].location.clone().unwrap_or_default();
        let (origin, main_path) = split_url(&main_loc);
        let main_path = if main_path.is_empty() { "/".to_string() } else { main_path };
        let mut by_path = HashMap::new();
        for (i, p) in parts.iter().enumerate() {
            if let Some(loc) = &p.location {
                let (o, path) = split_url(loc);
                if o == origin && !path.is_empty() {
                    by_path.entry(path).or_insert(i);
                }
            }
        }
        rewrite_references(&mut parts);
        Some(Mhtml { parts, by_path, main_path })
    }

    /// Where the page is served: its own path on the original site, so its
    /// relative links resolve to the right parts.
    pub fn main_path(&self) -> &str {
        &self.main_path
    }

    pub fn reply(&self, path_and_query: &str) -> Reply {
        let pq = path_and_query.split('#').next().unwrap_or("");
        let part = if let Some(n) = pq.strip_prefix(MHT_PARTS) {
            n.parse::<usize>().ok()
        } else if pq == self.main_path {
            Some(0)
        } else {
            self.by_path.get(pq).or_else(|| self.by_path.get(&percent_decode(pq))).copied()
        };
        match part.and_then(|i| self.parts.get(i)) {
            Some(p) => Reply::ok(p.content_type.clone(), p.body.clone()),
            None => Reply::not_found(),
        }
    }

}

/// Points absolute and `cid:` references in html and css parts at the parts
/// themselves, so nothing is fetched from the original site.
fn rewrite_references(parts: &mut [Part]) {
    let mut targets: Vec<(String, String)> = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let to = format!("{MHT_PARTS}{i}");
        if let Some(loc) = &p.location {
            if loc.contains("://") {
                targets.push((loc.clone(), to.clone()));
                if loc.contains('&') {
                    targets.push((loc.replace('&', "&amp;"), to.clone()));
                }
            }
        }
        if let Some(cid) = &p.cid {
            targets.push((format!("cid:{cid}"), to));
        }
    }
    // Longest first, so "https://a.com/x.png" wins over "https://a.com/".
    targets.sort_by_key(|t| std::cmp::Reverse(t.0.len()));
    for p in parts.iter_mut() {
        let ct = p.content_type.to_ascii_lowercase();
        if !(ct.starts_with("text/html") || ct.starts_with("text/css") || ct.starts_with("image/svg")) {
            continue;
        }
        let mut text = String::from_utf8_lossy(&p.body).into_owned();
        for (from, to) in &targets {
            text = replace_bounded(&text, from, to);
        }
        p.body = text.into_bytes();
    }
}

/// Replaces `from` only where it ends at a URL boundary, so a page URL that
/// is a prefix of other URLs doesn't mangle them.
fn replace_bounded(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        let after = rest[i + from.len()..].chars().next();
        let bounded = matches!(after, None | Some('"' | '\'' | ')' | ' ' | '\t' | '\r' | '\n' | '>' | '#'));
        out.push_str(&rest[..i]);
        out.push_str(if bounded { to } else { from });
        rest = &rest[i + from.len()..];
    }
    out.push_str(rest);
    out
}

/// "https://a.com/x/y.html?q#f" -> ("https://a.com", "/x/y.html?q").
fn split_url(url: &str) -> (String, String) {
    let url = url.split('#').next().unwrap_or("");
    let Some(scheme_end) = url.find("://") else { return (String::new(), String::new()) };
    let after = &url[scheme_end + 3..];
    let host_end = after.find(['/', '?']).unwrap_or(after.len());
    let origin = url[..scheme_end + 3 + host_end].to_ascii_lowercase();
    let mut path = after[host_end..].to_string();
    if path.starts_with('?') {
        path.insert(0, '/');
    }
    (origin, path)
}

fn split_headers(b: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(i) = find(b, b"\r\n\r\n") {
        return Some((&b[..i], &b[i + 4..]));
    }
    find(b, b"\n\n").map(|i| (&b[..i], &b[i + 2..]))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn split_on<'a>(b: &'a [u8], delim: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut rest = b;
    while let Some(i) = find(rest, delim) {
        out.push(&rest[..i]);
        rest = &rest[i + delim.len()..];
    }
    out.push(rest);
    out
}

fn trim_leading_newline(b: &[u8]) -> &[u8] {
    b.strip_prefix(b"\r\n").or_else(|| b.strip_prefix(b"\n")).unwrap_or(b)
}

fn trim_trailing_newline(b: &[u8]) -> &[u8] {
    b.strip_suffix(b"\r\n").or_else(|| b.strip_suffix(b"\n")).unwrap_or(b)
}

/// Unfolds continuation lines and returns (lowercase name, value) pairs.
fn parse_headers(b: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(b);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// A `key=value` or `key="value"` parameter of a header value.
fn param(value: &str, key: &str) -> Option<String> {
    for piece in value.split(';') {
        let piece = piece.trim();
        if let Some((k, v)) = piece.split_once('=') {
            if k.trim().eq_ignore_ascii_case(key) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn decode_base64(b: &[u8]) -> Vec<u8> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let mut out = Vec::with_capacity(b.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in b {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

fn decode_quoted_printable(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            // Soft line break.
            if b[i + 1..].starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if b[i + 1..].starts_with(b"\n") {
                i += 2;
                continue;
            }
            if i + 2 < b.len() {
                if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                    out.push(h * 16 + l);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// The webview

/// What the webview tells the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The page finished loading (used by --bench).
    Loaded,
    /// A link out of the file was clicked and not followed.
    Blocked(String),
    /// One of pry's own shortcuts, pressed while the page had focus.
    Key(Key),
    /// A file was dropped on the page: open it in pry, don't navigate.
    Open(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Close,
    Convert,
    Hex,
    Next,
    Prev,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Fullscreen,
    Escape,
    Menu,
}

/// Maps a key press inside the page to one of pry's shortcuts. Everything
/// else (Ctrl+F, Ctrl+C, Ctrl+A, Ctrl+P) stays with the page.
pub fn shortcut(vk: u32, ctrl: bool, alt: bool) -> Option<Key> {
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LEFT: u32 = 0x25;
    const VK_RIGHT: u32 = 0x27;
    const VK_F10: u32 = 0x79;
    const VK_F11: u32 = 0x7A;
    const VK_ADD: u32 = 0x6B;
    const VK_SUBTRACT: u32 = 0x6D;
    const VK_OEM_PLUS: u32 = 0xBB;
    const VK_OEM_MINUS: u32 = 0xBD;
    const VK_NUMPAD0: u32 = 0x60;
    // AltGr arrives as Ctrl+Alt: AltGr+Q types @ on a German keyboard and must
    // not close pry. (The main window's keys are already filtered by winit.)
    let ctrl = ctrl && !alt;
    match (vk, ctrl) {
        (0x57 | 0x51, true) => Some(Key::Close), // W, Q
        (0x45, true) => Some(Key::Convert),      // E
        (0x48, true) => Some(Key::Hex),          // H
        (VK_RIGHT, true) => Some(Key::Next),
        (VK_LEFT, true) => Some(Key::Prev),
        (VK_OEM_PLUS | VK_ADD, true) => Some(Key::ZoomIn),
        (VK_OEM_MINUS | VK_SUBTRACT, true) => Some(Key::ZoomOut),
        (0x30 | VK_NUMPAD0, true) => Some(Key::ZoomReset),
        (VK_F11, _) => Some(Key::Fullscreen),
        (VK_ESCAPE, false) => Some(Key::Escape),
        (VK_F10, false) => Some(Key::Menu),
        _ => None,
    }
}

struct Parent(isize);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(self.0).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(h));
        // Safety: the parent is pry's main window, which outlives the view.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

/// A live WebView2 child showing one page.
pub struct View {
    webview: wry::WebView,
    last: Option<(i32, i32, i32, i32, bool)>,
    zoom: f64,
}

impl View {
    /// Starts WebView2 inside `parent`. Blocks while the browser process
    /// comes up (about 150 to 400 ms the first time), so only call it once
    /// a page is really being opened.
    pub fn new(parent: isize, site: Site, on_event: impl Fn(Event) + Clone + 'static) -> Result<View, String> {
        use wry::WebViewBuilderExtWindows;
        let scripts = site.allows_scripts();
        let csp = site.csp();
        let site = Arc::new(site);
        let url = site.start_url();
        let data = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("pry").join("webview2"));
        let mut context = wry::WebContext::new(data);
        let (nav, newwin, load, dropped) = (on_event.clone(), on_event.clone(), on_event.clone(), on_event.clone());
        let builder = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_asynchronous_custom_protocol("pry".into(), move |_id, req, responder| {
                let site = site.clone();
                let pq = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
                // Reading the file happens off the UI thread.
                std::thread::spawn(move || {
                    let r = site.reply(&pq);
                    let resp = wry::http::Response::builder()
                        .status(r.status)
                        .header("Content-Type", r.content_type)
                        .header("Content-Security-Policy", csp)
                        .header("X-Content-Type-Options", "nosniff")
                        .header("Cache-Control", "no-store")
                        .body(Cow::Owned(r.body))
                        .unwrap_or_else(|_| wry::http::Response::new(Cow::Borrowed(&[][..])));
                    responder.respond(resp);
                });
            })
            .with_url(url)
            .with_devtools(false)
            .with_hotkeys_zoom(false)
            .with_autoplay(false)
            .with_incognito(true)
            .with_clipboard(false)
            .with_background_color((255, 255, 255, 255))
            .with_navigation_handler(move |u| {
                let inside = u.starts_with(&format!("{ORIGIN}/")) || u == ORIGIN || u.starts_with("about:blank");
                if !inside {
                    nav(Event::Blocked(u));
                }
                inside
            })
            .with_new_window_req_handler(move |u, _| {
                newwin(Event::Blocked(u));
                wry::NewWindowResponse::Deny
            })
            .with_download_started_handler(|_, _| false)
            .with_on_page_load_handler(move |e, _| {
                if matches!(e, wry::PageLoadEvent::Finished) {
                    load(Event::Loaded);
                }
            })
            .with_drag_drop_handler(move |e| {
                if let wry::DragDropEvent::Drop { paths, .. } = e {
                    if let Some(p) = paths.into_iter().next() {
                        dropped(Event::Open(p));
                    }
                }
                // Always handled here, so WebView2 never navigates to a file.
                true
            })
            .with_browser_accelerator_keys(true)
            .with_additional_browser_args(BROWSER_ARGS);
        // JavaScript stays off for every page and document. Only the Lottie
        // wrapper runs script: pry's pinned player and starter, under LOTTIE_CSP.
        let builder = if scripts { builder } else { builder.with_javascript_disabled() };
        let webview = builder
            .build_as_child(&Parent(parent))
            .map_err(|e| e.to_string())?;
        hook_shortcuts(&webview, on_event);
        Ok(View { webview, last: None, zoom: 1.0 })
    }

    /// Positions the view in physical pixels and shows or hides it.
    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32, visible: bool) {
        let now = (x, y, w, h, visible);
        if self.last == Some(now) {
            return;
        }
        self.last = Some(now);
        let _ = self.webview.set_bounds(wry::Rect {
            position: wry::dpi::PhysicalPosition::new(x, y).into(),
            size: wry::dpi::PhysicalSize::new(w.max(1) as u32, h.max(1) as u32).into(),
        });
        let _ = self.webview.set_visible(visible);
    }

    pub fn set_zoom(&mut self, zoom: f64) {
        if (zoom - self.zoom).abs() > f64::EPSILON {
            self.zoom = zoom;
            let _ = self.webview.zoom(zoom);
        }
    }

}

/// pry's own shortcuts keep working while the page has focus. WebView2 eats
/// key presses otherwise; this hook sees accelerator keys first.
fn hook_shortcuts(webview: &wry::WebView, on_event: impl Fn(Event) + 'static) {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use wry::WebViewExtWindows;
    let controller = webview.controller();
    let handler = webview2_com::AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut vk = 0u32;
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut vk)?;
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
            return Ok(());
        }
        let down = |key: i32| unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(key) } < 0;
        if let Some(k) = shortcut(vk, down(0x11), down(0x12)) {
            unsafe { args.SetHandled(true)? };
            on_event(Event::Key(k));
        }
        Ok(())
    }));
    let mut token = Default::default();
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(&handler, &mut token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_recognised() {
        assert!(is_page(b"<p>hi", "html"));
        assert!(is_page(b"<svg/>", "SVG"));
        assert!(is_page(b"\xEF\xBB\xBF  <!DOCTYPE html><html>", "txt"));
        assert!(is_page(b"<html lang=en>", ""));
        assert!(!is_page(b"fn main() {}", "rs"));
        assert!(!is_page(b"<?xml version=\"1.0\"?><note/>", "xml"));
    }

    #[test]
    fn percent_round_trip() {
        let name = "my page (1) #2.html";
        let enc = percent_encode_segment(name);
        assert_eq!(enc, "my%20page%20%281%29%20%232.html");
        assert_eq!(percent_decode(&enc), name);
        assert_eq!(percent_decode("bad%zzescape%2"), "bad%zzescape%2");
        assert_eq!(percent_decode("%E2%9C%93"), "\u{2713}");
    }

    #[test]
    fn folder_site_serves_inside_and_refuses_outside() {
        let dir = std::env::temp_dir().join(format!("pry-html-test-{}", std::process::id()));
        let sub = dir.join("page_files");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("my page.html"), b"<img src=page_files/a.png>").unwrap();
        std::fs::write(sub.join("a.png"), b"PNG").unwrap();
        let site = Site::for_file(&dir.join("my page.html"), None);
        assert_eq!(site.start_url(), "http://pry.localhost/my%20page.html");
        let page = site.reply("/my%20page.html");
        assert_eq!((page.status, page.content_type.as_str()), (200, "text/html"));
        let img = site.reply("/page_files/a.png?v=1");
        assert_eq!((img.status, img.content_type.as_str(), img.body.as_slice()), (200, "image/png", &b"PNG"[..]));
        for bad in ["/../secret.txt", "/page_files/../../x", "/C:/Windows/win.ini", "/%2e%2e/x", "/nope.css"] {
            assert_eq!(site.reply(bad).status, 404, "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn svg_gets_a_wrapper_page() {
        let site = Site::for_file(Path::new(r"C:\art\logo.svg"), None);
        assert_eq!(site.start_url(), "http://pry.localhost/__pry/svg");
        let w = site.reply("/__pry/svg");
        assert!(String::from_utf8(w.body).unwrap().contains("<img src=\"/logo.svg\""));
    }

    #[test]
    fn only_lottie_runs_script() {
        let page = Site::Generated { html: String::new(), zip: None };
        assert!(!page.allows_scripts());
        assert_eq!(page.csp(), CSP);
        let l = Site::Lottie { json: b"{}".to_vec(), player: PathBuf::from("x.js") };
        assert!(l.allows_scripts());
        assert!(LOTTIE_CSP.contains("script-src 'self'") && !LOTTIE_CSP.contains("unsafe-eval") && !LOTTIE_CSP.contains("http"));
        assert_eq!(l.reply("/__pry/anim.json").body, b"{}");
        assert_eq!(l.reply("/other").status, 404);
    }

    #[test]
    fn lottie_is_recognised() {
        let head = br#"{"v":"5.7.4","fr":30,"ip":0,"op":60,"w":100,"h":100,"layers":[]}"#;
        let d = std::env::temp_dir().join(format!("pry-lottie-{}.json", std::process::id()));
        std::fs::write(&d, head).unwrap();
        assert!(lottie_json(&d, head, "json").is_some());
        assert!(lottie_json(&d, b"{\"name\":1}", "json").is_none());
        std::fs::remove_file(&d).unwrap();
    }

    #[test]
    fn csp_blocks_scripts_and_the_network() {
        assert!(CSP.contains("default-src 'none'"));
        assert!(CSP.contains("script-src 'none'"));
        assert!(CSP.contains("form-action 'none'"));
        assert!(!CSP.contains("http"), "no remote origins: {CSP}");
    }

    const MHT: &str = "From: <Saved by Blink>\r\n\
Snapshot-Content-Location: https://example.com/blog/post.html\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/related;\r\n\
\ttype=\"text/html\";\r\n\
\tboundary=\"----Boundary--x\"\r\n\
\r\n\
------Boundary--x\r\n\
Content-Type: text/html\r\n\
Content-Transfer-Encoding: quoted-printable\r\n\
Content-Location: https://example.com/blog/post.html\r\n\
\r\n\
<html><link href=3D\"https://cdn.example.net/s.css\" rel=3Dstylesheet><img src=3D\"pic.png\">=\r\n\
<img src=3D\"https://example.com/blog/post.html.png\"><a href=3D\"https://example.com/blog/post.html#top\">t</a></html>\r\n\
------Boundary--x\r\n\
Content-Type: text/css\r\n\
Content-Location: https://cdn.example.net/s.css\r\n\
\r\n\
body{background:url(cid:img1@x)}\r\n\
------Boundary--x\r\n\
Content-Type: image/png\r\n\
Content-Transfer-Encoding: base64\r\n\
Content-Location: https://example.com/blog/pic.png\r\n\
Content-ID: <img1@x>\r\n\
\r\n\
UE5H\r\n\
------Boundary--x--\r\n";

    #[test]
    fn mhtml_parses_and_rewrites() {
        assert!(is_mhtml(MHT.as_bytes()));
        assert!(is_page(MHT.as_bytes(), "mht"));
        let m = Mhtml::parse(MHT.as_bytes()).expect("parses");
        assert_eq!(m.parts.len(), 3);
        assert_eq!(m.main_path(), "/blog/post.html");
        let html = String::from_utf8(m.parts[0].body.clone()).unwrap();
        // Cross-origin css points at its part; the soft line break is gone.
        assert!(html.contains("href=\"/__mht/1\""), "{html}");
        assert!(html.contains("<img src=\"pic.png\"><img"), "{html}");
        // A longer URL that merely starts with the page URL is left alone,
        // and the page's own URL with a fragment is rewritten.
        assert!(html.contains("https://example.com/blog/post.html.png"), "{html}");
        assert!(html.contains("href=\"/__mht/0#top\""), "{html}");
        // cid: in css.
        assert_eq!(String::from_utf8(m.parts[1].body.clone()).unwrap(), "body{background:url(/__mht/2)}");
        // Relative "pic.png" from /blog/post.html resolves by path.
        let pic = m.reply("/blog/pic.png");
        assert_eq!((pic.status, pic.body.as_slice()), (200, &b"PNG"[..]));
        assert_eq!(m.reply("/blog/post.html").status, 200);
        assert_eq!(m.reply("/__mht/1").content_type, "text/css");
        assert_eq!(m.reply("/__mht/9").status, 404);
        assert_eq!(m.reply("/other.html").status, 404);
    }

    #[test]
    fn mhtml_rejects_non_archives() {
        assert!(Mhtml::parse(b"<html></html>").is_none());
        assert!(Mhtml::parse(b"Content-Type: text/plain\r\n\r\nhi").is_none());
    }

    #[test]
    fn decoders() {
        assert_eq!(decode_base64(b"aGVs\r\nbG8="), b"hello");
        assert_eq!(decode_quoted_printable(b"a=3Db=\r\nc=\nd"), b"a=bcd");
        assert_eq!(decode_quoted_printable(b"end="), b"end=");
    }

    #[test]
    fn shortcuts_from_the_page() {
        assert_eq!(shortcut(0x57, true, false), Some(Key::Close));
        assert_eq!(shortcut(0xBB, true, false), Some(Key::ZoomIn));
        assert_eq!(shortcut(0x7A, false, false), Some(Key::Fullscreen));
        // Find, copy and select all stay with the page.
        assert_eq!(shortcut(0x46, true, false), None);
        assert_eq!(shortcut(0x43, true, false), None);
        assert_eq!(shortcut(0x41, true, false), None);
        assert_eq!(shortcut(0x57, false, false), None);
        // AltGr (Ctrl+Alt) types characters.
        for vk in [0x51, 0x57, 0x45, 0x30] {
            assert_eq!(shortcut(vk, true, true), None);
        }
    }
}
