// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Finding bundled tools, folder navigation, and "Open with" registration.

use std::path::{Path, PathBuf};

/// Looks for a bundled binary: next to pry.exe, then in `windows/vendor/`
/// for dev builds, then on PATH.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let mut candidates = vec![dir.join(name)];
    // target/{debug,release}/pry.exe -> windows/vendor/
    if let Some(root) = dir.parent().and_then(Path::parent) {
        candidates.push(root.join("vendor").join(name));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|p| p.join(name)));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// The file before or after `current` in its folder, in natural order.
/// Runs on a worker thread; directory listing is file IO.
pub fn neighbour(current: &Path, step: i32) -> Option<PathBuf> {
    let dir = current.parent()?;
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        // Stepping skips what Explorer hides (desktop.ini, Thumbs.db).
        .filter(|e| {
            use std::os::windows::fs::MetadataExt;
            const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
            e.path() == current || e.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN_OR_SYSTEM == 0)
        })
        // The sort key is made once per file, not on every comparison.
        .map(|e| {
            let path = e.path();
            (name_of(&path), path)
        })
        .collect();
    if files.len() < 2 {
        return None;
    }
    files.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    let me = name_of(current);
    let i = files.iter().position(|f| f.0 == me)? as i64;
    let n = files.len() as i64;
    Some(files.swap_remove((i + step as i64).rem_euclid(n) as usize).1)
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// "track2" before "track10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let da = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let db = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let na = std::str::from_utf8(&a[..da]).unwrap().trim_start_matches('0');
                let nb = std::str::from_utf8(&b[..db]).unwrap().trim_start_matches('0');
                let ord = na.len().cmp(&nb.len()).then(na.cmp(nb));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                a = &a[da..];
                b = &b[db..];
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(y);
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

/// Every extension pry offers itself for in "Open with". The list matches
/// what pry actually opens well: media, text and code, pages (v0.2) and
/// images (v0.4).
pub const OPEN_WITH: &[&str] = &[
    "ogg", "oga", "opus", "spx", "mka", "weba", "wma", "ape", "wv", "tta", "tak", "mpc", "ac3", "eac3", "dts", "amr",
    "dsf", "dff", "mod", "xm", "s3m", "it", "mp3", "wav", "flac", "aac", "m4a", "m4b", "aif", "aiff", "caf", "au",
    "mkv", "mk3d", "webm", "avi", "flv", "f4v", "wmv", "asf", "ogv", "ogm", "vob", "mpg", "mpeg", "m2v", "m2ts", "mts",
    "ts", "rm", "rmvb", "divx", "mxf", "nut", "ivf", "y4m", "dv", "wtv", "nsv", "amv", "mp4", "m4v", "mov", "3gp",
    "3g2", "txt", "md", "log", "csv", "tsv", "json", "jsonl", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf",
    "srt", "ass", "ssa", "vtt", "env", "rs", "swift", "py", "js", "jsx", "tsx", "css", "scss", "java", "kt", "c", "h", "cpp", "hpp", "cs",
    "go", "rb", "php", "lua", "sh", "ps1", "bat", "cmd", "sql", "lock", "gitignore", "jsonc", "properties", "html", "htm", "xhtml", "svg", "mht", "mhtml",
    // Images (v0.4). heic, avif, jxl and raw need their Windows codecs.
    "png", "apng", "jpg", "jpeg", "jfif", "gif", "bmp", "dib", "tif", "tiff", "webp", "ico", "avif", "heic", "heif", "jxl",
    "tga", "hdr", "exr", "qoi", "pbm", "pgm", "ppm", "pnm", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2",
    // Archives (v0.4) and documents (v0.5).
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "cab", "iso", "cbz", "cbr", "cb7",
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "epub",
];

const APP_KEY: &str = r"Software\Classes\Applications\pry.exe";

/// File kinds with their own icon: the ProgID suffix, the name Explorer
/// shows, and the icon's resource number in pry.exe (see build.rs).
const KINDS: &[(&str, &str, u16)] = &[
    ("text", "Text file", 2),
    ("video", "Video", 3),
    ("audio", "Audio", 4),
    ("image", "Image", 5),
    ("html", "Web page", 6),
    ("docs", "Document", 7),
    ("archive", "Archive", 8),
];

/// Which of `KINDS` an `OPEN_WITH` extension is.
fn kind_of(ext: &str) -> &'static str {
    match ext {
        "mkv" | "mk3d" | "webm" | "avi" | "flv" | "f4v" | "wmv" | "asf" | "ogv" | "ogm" | "vob" | "mpg" | "mpeg" | "m2v" | "m2ts" | "mts" | "rm" | "rmvb" | "divx"
        | "mxf" | "nut" | "ivf" | "y4m" | "dv" | "wtv" | "nsv" | "amv" | "mp4" | "m4v" | "mov" | "3gp" | "3g2" => "video",
        "ogg" | "oga" | "opus" | "spx" | "mka" | "weba" | "wma" | "ape" | "wv" | "tta" | "tak" | "mpc" | "ac3" | "eac3" | "dts" | "amr" | "dsf" | "dff" | "mod"
        | "xm" | "s3m" | "it" | "mp3" | "wav" | "flac" | "aac" | "m4a" | "m4b" | "aif" | "aiff" | "caf" | "au" => "audio",
        "png" | "apng" | "jpg" | "jpeg" | "jfif" | "gif" | "bmp" | "dib" | "tif" | "tiff" | "webp" | "ico" | "avif" | "heic" | "heif" | "jxl" | "tga" | "hdr"
        | "exr" | "qoi" | "pbm" | "pgm" | "ppm" | "pnm" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "rw2" => "image",
        "html" | "htm" | "xhtml" | "svg" | "mht" | "mhtml" => "html",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "rtf" | "epub" => "docs",
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz2" | "xz" | "txz" | "zst" | "tzst" | "cab" | "iso" | "cbz" | "cbr" | "cb7" => "archive",
        _ => "text",
    }
}

/// Adds pry to "Open with" for the current user. Never touches the default
/// app for any extension: it only adds `OpenWithProgids` entries and an
/// `Applications\pry.exe` key, which Windows lists but does not select.
pub fn register() -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;
    let exe = std::env::current_exe()?;
    let open = format!("\"{}\" \"%1\"", exe.display());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (app, _) = hkcu.create_subkey(APP_KEY)?;
    app.set_value("FriendlyAppName", &"pry")?;
    let (cmd, _) = app.create_subkey(r"shell\open\command")?;
    cmd.set_value("", &open)?;
    let (types, _) = app.create_subkey("SupportedTypes")?;
    for (kind, name, icon) in KINDS {
        let (progid, _) = hkcu.create_subkey(format!(r"Software\Classes\pry.{kind}"))?;
        progid.set_value("", &format!("{name} (pry)"))?;
        progid.set_value("FriendlyTypeName", &format!("{name} (pry)"))?;
        let (i, _) = progid.create_subkey("DefaultIcon")?;
        // A negative number is a resource id, not a position.
        i.set_value("", &format!("\"{}\",-{icon}", exe.display()))?;
        let (pcmd, _) = progid.create_subkey(r"shell\open\command")?;
        pcmd.set_value("", &open)?;
    }
    for ext in OPEN_WITH {
        types.set_value(format!(".{ext}"), &"")?;
        let (k, _) = hkcu.create_subkey(format!(r"Software\Classes\.{ext}\OpenWithProgids"))?;
        k.set_value(format!("pry.{}", kind_of(ext)), &"")?;
        // Older versions used one ProgID for everything.
        if let Ok(k) = hkcu.open_subkey_with_flags(format!(r"Software\Classes\.{ext}\OpenWithProgids"), KEY_ALL_ACCESS) {
            let _ = k.delete_value("pry.file");
        }
    }
    let _ = hkcu.delete_subkey_all(r"Software\Classes\pry.file");
    // "Compress with pry" on files and folders (v0.4). Explorer runs it once
    // per selected item; the resident pry gathers them into one archive.
    for class in COMPRESS_CLASSES {
        let (verb, _) = hkcu.create_subkey(format!(r"Software\Classes\{class}\shell\{COMPRESS_VERB}"))?;
        verb.set_value("MUIVerb", &"Compress with pry")?;
        verb.set_value("Icon", &format!("\"{}\",0", exe.display()))?;
        let (c, _) = verb.create_subkey("command")?;
        c.set_value("", &format!("\"{}\" --compress \"%1\"", exe.display()))?;
    }
    notify_shell();
    Ok(())
}

const COMPRESS_VERB: &str = "pry.compress";
/// Every file, and folders. HKCU only.
const COMPRESS_CLASSES: &[&str] = &["*", "Directory"];

pub fn unregister() -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(APP_KEY);
    let progids: Vec<String> = KINDS.iter().map(|(k, ..)| format!("pry.{k}")).chain(["pry.file".into()]).collect();
    for p in &progids {
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{p}"));
    }
    for class in COMPRESS_CLASSES {
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{class}\shell\{COMPRESS_VERB}"));
    }
    // Resident-mode settings and the sign-in entry, if pry made one.
    crate::resident::forget();
    for ext in OPEN_WITH {
        if let Ok(k) = hkcu.open_subkey_with_flags(format!(r"Software\Classes\.{ext}\OpenWithProgids"), KEY_ALL_ACCESS) {
            for p in &progids {
                let _ = k.delete_value(p);
            }
        }
    }
    notify_shell();
    Ok(())
}

fn notify_shell() {
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, a: *const std::ffi::c_void, b: *const std::ffi::c_void);
    }
    // SHCNE_ASSOCCHANGED, SHCNF_IDLIST
    unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_offered_in_open_with() {
        // Regression: each new viewer must also be offered in Open with; the image viewer first shipped without it.
        for ext in ["png", "jpg", "jpeg", "gif", "webp", "heic", "avif", "bmp", "tiff", "zip", "7z", "rar", "tar", "gz", "pdf", "docx", "xlsx", "pptx", "odt", "epub", "rtf", "doc"] {
            assert!(OPEN_WITH.contains(&ext), "{ext} missing from Open with");
        }
    }

    #[test]
    fn every_open_with_type_has_an_icon_kind() {
        for ext in OPEN_WITH {
            assert!(KINDS.iter().any(|(k, ..)| *k == kind_of(ext)), "{ext}");
        }
        assert_eq!(kind_of("env"), "text");
        assert_eq!(kind_of("mkv"), "video");
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["track10.mp3", "track2.mp3", "Track1.mp3", "a.txt", "track02b.mp3"];
        v.sort_by(|a, b| natural_cmp(&a.to_lowercase(), &b.to_lowercase()));
        assert_eq!(v, ["a.txt", "Track1.mp3", "track2.mp3", "track02b.mp3", "track10.mp3"]);
    }

    #[test]
    fn neighbour_wraps() {
        let dir = std::env::temp_dir().join(format!("pry-nb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["1.txt", "2.txt", "10.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let next = neighbour(&dir.join("2.txt"), 1).unwrap();
        assert_eq!(next.file_name().unwrap(), "10.txt");
        let wrap = neighbour(&dir.join("10.txt"), 1).unwrap();
        assert_eq!(wrap.file_name().unwrap(), "1.txt");
        let prev = neighbour(&dir.join("1.txt"), -1).unwrap();
        assert_eq!(prev.file_name().unwrap(), "10.txt");
        let _ = std::fs::remove_dir_all(dir);
    }
}
