// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Archives (v0.4): list, preview and extract. Spec: docs/archives.md.
//!
//! - zip, 7z, tar and tar.gz/.bz2/.xz/.zst (and bare .gz/.bz2/.xz/.zst) are
//!   read in-process by pure-Rust crates.
//! - rar (v4 and v5), cab, iso, cpio, lzh, ar and xar go through Windows'
//!   own bsdtar (System32\tar.exe, libarchive). pry never writes rar.
//! - Every entry name is joined with `safepath::safe_join`: nothing lands
//!   outside the target folder, and links are skipped, never created.
//! - Extraction goes to a hidden folder next to the archive that is renamed
//!   to a free name (`name`, `name (1)`) only after a clean finish.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::convert::State;
use crate::safepath::safe_join;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comp {
    None,
    Gz,
    Bz2,
    Xz,
    Zst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    Tar(Comp),
    /// One compressed file, not a tar: `notes.txt.gz`.
    Single(Comp),
    /// Read by Windows' bsdtar.
    System,
}

impl Format {
    /// From detection's name for the file (see detect.rs), and for
    /// compressed streams a peek at what's inside.
    pub fn from_detected(name: &str, path: &Path) -> Option<Format> {
        let comp = match name {
            "zip" => return Some(Format::Zip),
            "7z" => return Some(Format::SevenZ),
            "tar" => return Some(Format::Tar(Comp::None)),
            "rar" | "cab" | "iso" => return Some(Format::System),
            "gzip" => Comp::Gz,
            "bzip2" => Comp::Bz2,
            "xz" => Comp::Xz,
            "zstd" => Comp::Zst,
            _ => return None,
        };
        let mut head = [0u8; 512];
        let n = open_stream(path, comp).ok().map(|mut r| read_up_to(&mut r, &mut head)).unwrap_or(0);
        Some(if n >= 262 && &head[257..262] == b"ustar" { Format::Tar(comp) } else { Format::Single(comp) })
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::SevenZ => "7z",
            Format::Tar(Comp::None) => "tar",
            Format::Tar(Comp::Gz) => "tar.gz",
            Format::Tar(Comp::Bz2) => "tar.bz2",
            Format::Tar(Comp::Xz) => "tar.xz",
            Format::Tar(Comp::Zst) => "tar.zst",
            Format::Single(Comp::Gz) => "gzip",
            Format::Single(Comp::Bz2) => "bzip2",
            Format::Single(Comp::Xz) => "xz",
            Format::Single(Comp::Zst) => "zstd",
            Format::Single(Comp::None) => "file",
            Format::System => "archive",
        }
    }
}

fn read_up_to(r: &mut dyn Read, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

/// A decompressing reader over the file.
fn open_stream(path: &Path, comp: Comp) -> std::io::Result<Box<dyn Read>> {
    let f = BufReader::new(File::open(path)?);
    Ok(match comp {
        Comp::None => Box::new(f),
        Comp::Gz => Box::new(flate2::read::MultiGzDecoder::new(f)),
        Comp::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(f)),
        Comp::Xz => Box::new(lzma_rust2::XzReader::new(f, true)),
        Comp::Zst => Box::new(ruzstd::decoding::StreamingDecoder::new(f).map_err(|e| std::io::Error::other(e.to_string()))?),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub packed: Option<u64>,
    pub dir: bool,
    pub encrypted: bool,
    /// A link, shown but never extracted.
    pub link: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The archive (or an entry) is encrypted and no password was given.
    NeedPassword,
    WrongPassword,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NeedPassword => write!(f, "it needs a password"),
            Error::WrongPassword => write!(f, "the password is wrong"),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}

fn other(e: impl std::fmt::Display) -> Error {
    Error::Other(e.to_string())
}

fn system_tar() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("tar.exe")
}

// ---------------------------------------------------------------------------
// Listing

pub fn list(path: &Path, format: Format) -> Result<Vec<Entry>, Error> {
    match format {
        Format::Zip => {
            let z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(other)?)).map_err(other)?;
            let mut out = Vec::with_capacity(z.len());
            for i in 0..z.len() {
                // From the central directory alone: by_index_raw would also
                // seek to and read every entry's local header.
                let f = z.by_index_data(i).map_err(other)?;
                out.push(Entry {
                    name: f.name().map(|n| n.into_owned()).unwrap_or_else(|_| format!("entry {i}")),
                    size: f.size(),
                    packed: Some(f.compressed_size()),
                    dir: f.is_dir(),
                    encrypted: f.encrypted(),
                    link: f.is_symlink(),
                });
            }
            Ok(out)
        }
        Format::SevenZ => {
            let a = match sevenz_rust2::Archive::open(path) {
                Ok(a) => a,
                Err(e) if seven_needs_password(&e) => return Err(Error::NeedPassword),
                Err(e) => return Err(other(e)),
            };
            let encrypted = a.blocks.iter().any(|b| b.coders.iter().any(|c| c.encoder_method_id() == sevenz_rust2::EncoderMethod::ID_AES256_SHA256));
            Ok(a.files
                .iter()
                .map(|f| Entry { name: f.name.clone(), size: f.size, packed: None, dir: f.is_directory, encrypted: encrypted && f.has_stream, link: false })
                .collect())
        }
        Format::Tar(comp) => {
            let mut t = tar::Archive::new(open_stream(path, comp).map_err(other)?);
            let mut out = Vec::new();
            for e in t.entries().map_err(other)? {
                let e = e.map_err(other)?;
                let kind = e.header().entry_type();
                out.push(Entry {
                    name: e.path().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default(),
                    size: e.header().size().unwrap_or(0),
                    packed: None,
                    dir: kind.is_dir(),
                    encrypted: false,
                    link: kind.is_symlink() || kind.is_hard_link(),
                });
            }
            Ok(out)
        }
        Format::Single(_) => Ok(vec![Entry { name: single_name(path), size: 0, packed: std::fs::metadata(path).ok().map(|m| m.len()), dir: false, encrypted: false, link: false }]),
        Format::System => {
            let out = Command::new(system_tar())
                .arg("-tvf")
                .arg(path)
                .stdin(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| Error::Other(format!("couldn't run Windows' tar.exe: {e}")))?;
            let err = String::from_utf8_lossy(&out.stderr);
            if !out.status.success() && out.stdout.is_empty() {
                return Err(classify_tar_error(&err));
            }
            Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_tar_line).collect())
        }
    }
}

/// Why reading a 7z's entries failed. Bad data means a wrong password only
/// when one was given; without one the archive is damaged.
fn seven_read_error(message: String, had_password: bool) -> Error {
    let s = message.to_ascii_lowercase();
    if !had_password && s.contains("password") {
        Error::NeedPassword
    } else if had_password && (s.contains("password") || s.contains("checksum") || s.contains("crc")) {
        Error::WrongPassword
    } else {
        Error::Other(message)
    }
}

fn seven_needs_password(e: &sevenz_rust2::Error) -> bool {
    let s = e.to_string().to_ascii_lowercase();
    s.contains("password")
}

fn classify_tar_error(stderr: &str) -> Error {
    let s = stderr.to_ascii_lowercase();
    // libarchive can't decrypt rar at all; for encrypted rar data bsdtar says
    // "Prefix found: Illegal byte sequence" or "Decryption is unsupported".
    if s.contains("prefix found") || s.contains("decryption is unsupported") || s.contains("encryption is not supported") {
        return Error::Other("it's encrypted, and Windows' tar.exe can't decrypt this kind of archive (encrypted rar isn't supported)".into());
    }
    if s.contains("passphrase") || s.contains("password") || s.contains("encrypt") {
        if s.contains("incorrect") || s.contains("wrong") {
            Error::WrongPassword
        } else {
            Error::NeedPassword
        }
    } else {
        // The first real error, not bsdtar's closing "Error exit delayed" line.
        let line = stderr.lines().map(str::trim).find(|l| !l.is_empty() && !l.contains("Error exit delayed")).unwrap_or("tar.exe failed");
        Error::Other(line.trim_start_matches("tar.exe: ").to_string())
    }
}

/// `notes.txt.gz` -> `notes.txt`.
pub fn single_name(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for ext in [".gz", ".bz2", ".xz", ".zst", ".zstd", ".tgz", ".z"] {
        if name.to_ascii_lowercase().ends_with(ext) && name.len() > ext.len() {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    format!("{name}.out")
}

/// One line of `tar -tv`: `-rw-r--r--  0 user group  20 Jun 26  2011 dir/a b.txt`.
pub fn parse_tar_line(line: &str) -> Option<Entry> {
    let mut rest = line;
    let mut field = || {
        rest = rest.trim_start();
        let end = rest.find(' ').unwrap_or(rest.len());
        let (f, r) = rest.split_at(end);
        rest = r;
        f
    };
    let perms = field();
    let _links = field();
    let _uid = field();
    let _gid = field();
    let size: u64 = field().parse().ok()?;
    let _month = field();
    let _day = field();
    let _year_or_time = field();
    let name = rest.strip_prefix(' ')?.to_string();
    let link = perms.starts_with('l') || perms.starts_with('h');
    let name = if link { name.split(" -> ").next().unwrap_or(&name).split(" link to ").next().unwrap_or(&name).to_string() } else { name };
    Some(Entry { dir: perms.starts_with('d'), name: name.trim_end_matches('/').to_string(), size, packed: None, encrypted: false, link })
}

// ---------------------------------------------------------------------------
// Extracting

/// Counts bytes written, for progress, and stops on cancel.
struct Progress<'a> {
    state: &'a Mutex<State>,
    cancel: &'a AtomicBool,
    on_change: &'a dyn Fn(),
    done: u64,
    total: Option<u64>,
    last: std::time::Instant,
}

impl Progress<'_> {
    fn add(&mut self, n: u64) -> std::io::Result<()> {
        self.done += n;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        if self.last.elapsed().as_millis() >= 100 {
            // State::Running counts seconds for media; here it's bytes.
            *self.state.lock().unwrap() = State::Running { done: self.done as f64, total: self.total.map(|t| t as f64) };
            (self.on_change)();
            self.last = std::time::Instant::now();
        }
        Ok(())
    }
}

fn copy_with(progress: &mut Progress, from: &mut dyn Read, to: &Path) -> Result<(), Error> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(other)?;
    }
    let mut out = std::io::BufWriter::new(File::create(to).map_err(other)?);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(read_error(e)),
        };
        out.write_all(&buf[..n]).map_err(other)?;
        progress.add(n as u64).map_err(other)?;
    }
    out.flush().map_err(other)
}

fn read_error(e: std::io::Error) -> Error {
    let s = e.to_string().to_ascii_lowercase();
    if s.contains("password") || s.contains("checksum") && s.contains("aes") {
        Error::WrongPassword
    } else {
        other(e)
    }
}

/// What extraction did besides writing files.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub files: u64,
    /// Links, and names that would have escaped the folder.
    pub skipped: Vec<String>,
}

/// Extracts everything (or only `only`, by entry name) into `dest`, which
/// must exist. Entries that would escape `dest` are skipped and reported.
#[allow(clippy::too_many_arguments)]
pub fn extract_into(
    path: &Path,
    format: Format,
    dest: &Path,
    password: Option<&str>,
    only: Option<&str>,
    total: Option<u64>,
    state: &Mutex<State>,
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
    on_change: &dyn Fn(),
) -> Result<Report, Error> {
    let mut p = Progress { state, cancel, on_change, done: 0, total, last: std::time::Instant::now() };
    let mut report = Report::default();
    let wanted = |name: &str| only.is_none_or(|o| o == name.trim_end_matches('/'));
    match format {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(path).map_err(other)?)).map_err(other)?;
            for i in 0..z.len() {
                let (name, encrypted, link, dir) = {
                    let f = z.by_index_raw(i).map_err(other)?;
                    (f.name().map(|n| n.into_owned()).unwrap_or_default(), f.encrypted(), f.is_symlink(), f.is_dir())
                };
                if !wanted(&name) {
                    continue;
                }
                let Ok(target) = safe_join(dest, &name) else {
                    report.skipped.push(name);
                    continue;
                };
                if link {
                    report.skipped.push(name);
                    continue;
                }
                if dir {
                    std::fs::create_dir_all(&target).map_err(other)?;
                    continue;
                }
                let mut f = if encrypted {
                    let pw = password.ok_or(Error::NeedPassword)?;
                    match z.by_index_decrypt(i, pw.as_bytes()) {
                        Ok(f) => f,
                        Err(zip::result::ZipError::InvalidPassword) => return Err(Error::WrongPassword),
                        Err(e) => return Err(other(e)),
                    }
                } else {
                    z.by_index(i).map_err(other)?
                };
                copy_with(&mut p, &mut f, &target)?;
                report.files += 1;
            }
        }
        Format::SevenZ => {
            let pw = password.map(sevenz_rust2::Password::from).unwrap_or_else(sevenz_rust2::Password::empty);
            let mut r = match sevenz_rust2::ArchiveReader::open(path, pw) {
                Ok(r) => r,
                Err(e) if seven_needs_password(&e) => return Err(if password.is_some() { Error::WrongPassword } else { Error::NeedPassword }),
                Err(e) => return Err(other(e)),
            };
            let mut failure: Option<Error> = None;
            let res = r.for_each_entries(|entry, reader| {
                if !wanted(&entry.name) {
                    std::io::copy(reader, &mut std::io::sink())?;
                    return Ok(true);
                }
                let Ok(target) = safe_join(dest, &entry.name) else {
                    report.skipped.push(entry.name.clone());
                    std::io::copy(reader, &mut std::io::sink())?;
                    return Ok(true);
                };
                if entry.is_directory {
                    std::fs::create_dir_all(&target)?;
                    return Ok(true);
                }
                if let Err(e) = copy_with(&mut p, reader, &target) {
                    failure = Some(e);
                    return Ok(false);
                }
                report.files += 1;
                Ok(true)
            });
            if let Some(e) = failure {
                return Err(e);
            }
            if let Err(e) = res {
                return Err(seven_read_error(e.to_string(), password.is_some()));
            }
        }
        Format::Tar(comp) => {
            let mut t = tar::Archive::new(open_stream(path, comp).map_err(other)?);
            for e in t.entries().map_err(other)? {
                let mut e = e.map_err(other)?;
                let name = e.path().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                if !wanted(&name) {
                    continue;
                }
                let kind = e.header().entry_type();
                let Ok(target) = safe_join(dest, &name) else {
                    report.skipped.push(name);
                    continue;
                };
                if kind.is_dir() {
                    std::fs::create_dir_all(&target).map_err(other)?;
                } else if kind.is_file() || kind == tar::EntryType::Continuous || kind == tar::EntryType::GNUSparse {
                    copy_with(&mut p, &mut e, &target)?;
                    report.files += 1;
                } else {
                    // Links, devices, fifos: never created.
                    report.skipped.push(name);
                }
            }
        }
        Format::Single(comp) => {
            let name = single_name(path);
            let target = safe_join(dest, &name).map_err(|_| Error::Other("bad file name".into()))?;
            copy_with(&mut p, &mut open_stream(path, comp).map_err(other)?, &target)?;
            report.files += 1;
        }
        Format::System => {
            // bsdtar's defaults refuse "..", absolute paths and writing
            // through symlinks; -P is never passed. It has no switch to
            // leave links out, so they're deleted afterwards.
            let mut cmd = Command::new(system_tar());
            cmd.arg("-x").arg("-f").arg(path).arg("-C").arg(dest);
            if let Some(pw) = password {
                cmd.arg("--passphrase").arg(pw);
            }
            if let Some(o) = only {
                cmd.arg("--").arg(literal_pattern(o));
            }
            let mut child = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| Error::Other(format!("couldn't run Windows' tar.exe: {e}")))?;
            let mut pipe = child.stderr.take();
            let errors = std::thread::spawn(move || {
                let (mut kept, mut buf) = (Vec::new(), [0; 4096]);
                while let Some(n) = pipe.as_mut().and_then(|p| p.read(&mut buf).ok()).filter(|&n| n > 0) {
                    kept.extend_from_slice(&buf[..n]);
                    // The reason is in the last lines.
                    kept.drain(..kept.len().saturating_sub(16 << 10));
                }
                kept
            });
            *child_slot.lock().unwrap() = Some(child);
            let out = loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let mut slot = child_slot.lock().unwrap();
                let Some(c) = slot.as_mut() else { return Err(Error::Other("cancelled".into())) };
                if let Ok(Some(_)) = c.try_wait() {
                    break slot.take().unwrap().wait().map_err(other)?;
                }
                drop(slot);
                (on_change)();
            };
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Other("cancelled".into()));
            }
            let errors = errors.join().unwrap_or_default();
            if !out.success() {
                return Err(classify_tar_error(&String::from_utf8_lossy(&errors)));
            }
            remove_links(dest, &list(path, format).unwrap_or_default());
            report.files = count_files(dest);
        }
    }
    Ok(report)
}

/// bsdtar reads a member name as a glob: `a[1].txt` would extract `a1.txt`.
fn literal_pattern(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '[' | ']' | '*' | '?' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Deletes every symlink or junction under `dest`, then the hard links the
/// listing names. In that order, so no remaining path runs through a link.
fn remove_links(dest: &Path, entries: &[Entry]) {
    fn symlinks(dir: &Path) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_symlink() {
                let _ = std::fs::remove_file(e.path()).or_else(|_| std::fs::remove_dir(e.path()));
            } else if t.is_dir() {
                symlinks(&e.path());
            }
        }
    }
    symlinks(dest);
    for e in entries.iter().filter(|e| e.link) {
        if let Ok(p) = safe_join(dest, &e.name) {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn count_files(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| if e.path().is_dir() { count_files(&e.path()) } else { 1 }).sum())
        .unwrap_or(0)
}

/// `dir/name`, or `dir/name (1)`... whichever doesn't exist.
pub fn unique_dir(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    (1..).map(|n| dir.join(format!("{name} ({n})"))).find(|p| !p.exists()).expect("a free name")
}

/// The folder name an archive extracts to: `photos.tar.gz` -> `photos`.
pub fn folder_name(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into());
    let lower = name.to_ascii_lowercase();
    for ext in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".txz", ".tzst", ".zip", ".7z", ".tar", ".rar", ".cab", ".iso", ".gz", ".bz2", ".xz", ".zst", ".cbz", ".cbr", ".cb7", ".jar", ".apk"] {
        if lower.ends_with(ext) && name.len() > ext.len() {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    format!("{name} (extracted)")
}

/// Extracts the whole archive next to itself, through a hidden temp folder.
pub fn extract_all(
    path: &Path,
    format: Format,
    password: Option<&str>,
    total: Option<u64>,
    state: &Mutex<State>,
    cancel: &AtomicBool,
    child: &Mutex<Option<Child>>,
    on_change: &dyn Fn(),
) -> Result<(PathBuf, Report), Error> {
    let parent = path.parent().ok_or_else(|| Error::Other("the archive has no folder".into()))?;
    let name = folder_name(path);
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tmp = parent.join(format!(".{name}.pry-{}-{}.part", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(other)?;
    match extract_into(path, format, &tmp, password, None, total, state, cancel, child, on_change) {
        Ok(report) => {
            let fin = unique_dir(parent, &name);
            std::fs::rename(&tmp, &fin).map_err(|e| {
                let _ = std::fs::remove_dir_all(&tmp);
                Error::Other(format!("couldn't save {}: {e}", fin.display()))
            })?;
            Ok((fin, report))
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(e)
        }
    }
}

/// Extracts one entry into a fresh temp folder, for previewing in pry.
pub fn extract_preview(path: &Path, format: Format, name: &str, password: Option<&str>) -> Result<PathBuf, Error> {
    let base = std::env::temp_dir().join("pry-preview");
    let dir = base.join(format!("{}-{}", std::process::id(), PREVIEW_N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).map_err(other)?;
    let (st, ca, ch) = (Mutex::new(State::Probing), AtomicBool::new(false), Mutex::new(None));
    extract_into(path, format, &dir, password, Some(name), None, &st, &ca, &ch, &|| {})?;
    let file = safe_join(&dir, name).map_err(|_| Error::Other("bad entry name".into()))?;
    if file.is_file() {
        Ok(file)
    } else {
        Err(Error::Other("that entry has no data to show".into()))
    }
}

static PREVIEW_N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether `path` is one of the temporary copies `extract_preview` makes.
pub fn is_preview(path: &Path) -> bool {
    path.starts_with(std::env::temp_dir().join("pry-preview"))
}

/// Removes this process's preview files (on exit).
pub fn clean_previews() {
    let base = std::env::temp_dir().join("pry-preview");
    let mine = format!("{}-", std::process::id());
    if let Ok(rd) = std::fs::read_dir(&base) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&mine) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

// ---------------------------------------------------------------------------
// The view: a plain list, like the text view.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Vec2};

/// The archive password box. True when Enter was pressed in it; that Enter is
/// used up, or the list would also open the selected entry with it.
pub fn password_field(ui: &mut egui::Ui, rect: Rect, password: &mut String) -> bool {
    let field = egui::TextEdit::singleline(password).id(egui::Id::new("archive-password")).password(true).font(FontId::proportional(13.0));
    let enter = ui.put(rect, field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if enter {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    enter
}

pub struct View {
    pub format: Format,
    pub entries: Vec<Entry>,
    pub encrypted: bool,
    top: usize,
    scroll_px: f32,
    pub selected: Option<usize>,
    /// Ctrl+F: the name filter being typed.
    filter: Option<String>,
    /// The entries that pass it, as indexes; redone only when it changes.
    shown: Vec<usize>,
}

/// Entries whose name contains `q`, ignoring case.
fn matching(entries: &[Entry], q: &str) -> Vec<usize> {
    let q = q.to_lowercase();
    (0..entries.len()).filter(|&i| q.is_empty() || entries[i].name.replace('\\', "/").to_lowercase().contains(&q)).collect()
}

impl View {
    pub fn new(format: Format, entries: Vec<Entry>) -> View {
        let encrypted = entries.iter().any(|e| e.encrypted);
        let shown = matching(&entries, "");
        View { format, entries, encrypted, top: 0, scroll_px: 0.0, selected: None, filter: None, shown }
    }

    pub fn total_size(&self) -> u64 {
        self.entries.iter().filter(|e| !e.dir).map(|e| e.size).sum()
    }

    /// Draws the list. Returns an entry name when one was double-clicked
    /// (or Enter pressed on it), to preview it.
    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, zoom: f32) -> Option<String> {
        let font = FontId::monospace(13.0 * zoom);
        let row_h = ui.fonts_mut(|f| f.row_height(&font)).ceil() + 3.0;
        let body = rect.shrink2(Vec2::new(10.0, 6.0));
        let painter = ui.painter_at(rect);
        let files = self.entries.iter().filter(|e| !e.dir).count();
        let mut head = format!("{} · {} files · {}", self.format.label(), files, human_size(self.total_size()));
        if self.encrypted {
            head.push_str(" · encrypted");
        }
        painter.text(body.left_top(), egui::Align2::LEFT_TOP, head, FontId::proportional(14.0), Color32::from_gray(230));
        // Keys go to a text field (password, filter) while it's focused.
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        let mut top_y = body.min.y + row_h + 8.0;
        let (find, esc) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::F), i.key_pressed(egui::Key::Escape)));
        if find {
            self.filter.get_or_insert_default();
        }
        if esc && self.filter.take().is_some() {
            self.shown = matching(&self.entries, "");
        }
        if let Some(q) = &mut self.filter {
            painter.text(Pos2::new(body.min.x, top_y + 10.0), egui::Align2::LEFT_CENTER, "find", FontId::proportional(13.0), Color32::from_gray(150));
            let field = Rect::from_min_size(Pos2::new(body.min.x + 40.0, top_y), Vec2::new(220.0, 20.0));
            let r = ui.put(field, egui::TextEdit::singleline(q));
            if find {
                r.request_focus();
            }
            if r.changed() {
                self.shown = matching(&self.entries, q);
                // Nothing hidden stays selected.
                (self.selected, self.top) = (None, 0);
            }
            top_y += 28.0;
        }
        let list = Rect::from_min_max(Pos2::new(body.min.x, top_y), body.max);
        let visible = ((list.height() / row_h).floor() as usize).max(1);
        let max_top = self.shown.len().saturating_sub(visible);

        let resp = ui.interact(list, ui.scope_id().with("archive"), Sense::click());
        let (wheel, down, up, pgdn, pgup, enter) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::PageDown),
                i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::Enter),
            )
        });
        let (down, up, pgdn, pgup, enter) = if typing { (false, false, false, false, false) } else { (down, up, pgdn, pgup, enter) };
        if resp.hovered() {
            self.scroll_px -= wheel;
        }
        let whole = (self.scroll_px / row_h).trunc();
        let mut top = self.top as i64 + whole as i64;
        self.scroll_px -= whole * row_h;
        let n = self.shown.len();
        if n > 0 {
            if down || up || pgdn || pgup {
                let mut sel = self.selected.and_then(|s| self.shown.iter().position(|&i| i == s)).map_or(-1, |s| s as i64);
                sel += down as i64 - up as i64 + (pgdn as i64 - pgup as i64) * visible as i64;
                let s = sel.clamp(0, n as i64 - 1);
                self.selected = Some(self.shown[s as usize]);
                if s < top {
                    top = s;
                }
                if s >= top + visible as i64 {
                    top = s - visible as i64 + 1;
                }
            }
        }
        self.top = (top.max(0) as usize).min(max_top);

        let mut open = None;
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some(&i) = self.shown.get(self.top + ((p.y - list.min.y) / row_h) as usize) {
                self.selected = Some(i);
                if resp.double_clicked() && !self.entries[i].dir {
                    open = Some(self.entries[i].name.clone());
                }
            }
        }
        if enter {
            if let Some(i) = self.selected.filter(|&i| !self.entries[i].dir) {
                open = Some(self.entries[i].name.clone());
            }
        }

        let size_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * 10.0;
        let painter = ui.painter_at(list);
        for (row, &i) in self.shown.iter().skip(self.top).take(visible).enumerate() {
            let e = &self.entries[i];
            let y = list.min.y + row as f32 * row_h;
            if self.selected == Some(i) {
                painter.rect_filled(Rect::from_min_size(Pos2::new(list.min.x - 4.0, y - 1.0), Vec2::new(list.width() + 8.0, row_h)), 0.0, Color32::from_gray(38));
            }
            let size = if e.dir || e.link { String::new() } else { human_size(e.size) };
            painter.text(Pos2::new(list.min.x + size_w, y), egui::Align2::RIGHT_TOP, size, font.clone(), Color32::from_gray(140));
            let mut name = e.name.replace('\\', "/"); // some zippers store backslashes
            if e.dir {
                name.push('/');
            }
            if e.link {
                name.push_str("  (link, not extracted)");
            }
            if e.encrypted {
                name.push_str("  ■");
            }
            let color = if e.dir { Color32::from_gray(170) } else { Color32::from_gray(230) };
            painter.text(Pos2::new(list.min.x + size_w + 16.0, y), egui::Align2::LEFT_TOP, name, font.clone(), color);
        }
        open
    }
}

// ---------------------------------------------------------------------------
// Compressing (v0.4, part 3). pry writes zip, 7z and the tar family; never rar.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
}

pub const OUTS: &[Out] = &[Out::Zip, Out::SevenZ, Out::Tar, Out::TarGz, Out::TarXz, Out::TarZst, Out::TarBz2];

impl Out {
    pub fn ext(self) -> &'static str {
        match self {
            Out::Zip => "zip",
            Out::SevenZ => "7z",
            Out::Tar => "tar",
            Out::TarGz => "tar.gz",
            Out::TarXz => "tar.xz",
            Out::TarZst => "tar.zst",
            Out::TarBz2 => "tar.bz2",
        }
    }

    pub fn parse(s: &str) -> Option<Out> {
        let s = s.trim_start_matches('.').to_ascii_lowercase();
        let s = match s.as_str() {
            "tgz" => "tar.gz",
            "txz" => "tar.xz",
            "tzst" => "tar.zst",
            "tbz2" | "tbz" => "tar.bz2",
            other => other,
        };
        OUTS.iter().copied().find(|o| o.ext() == s)
    }

    /// Only 7z takes a password (AES-256, file names encrypted too).
    pub fn takes_password(self) -> bool {
        self == Out::SevenZ
    }
}

/// Files and folders to pack, with their names inside the archive. Links
/// and other reparse points are skipped, so nothing outside is pulled in
/// and loops can't happen.
pub fn gather(sources: &[PathBuf]) -> Result<Vec<(PathBuf, String, bool)>, Error> {
    fn walk(path: &Path, name: String, out: &mut Vec<(PathBuf, String, bool)>) -> std::io::Result<()> {
        let md = std::fs::symlink_metadata(path)?;
        if md.file_type().is_symlink() {
            return Ok(());
        }
        if md.is_dir() {
            out.push((path.to_path_buf(), format!("{name}/"), true));
            let mut kids: Vec<_> = std::fs::read_dir(path)?.flatten().collect();
            kids.sort_by_key(|e| e.file_name());
            for k in kids {
                walk(&k.path(), format!("{name}/{}", k.file_name().to_string_lossy()), out)?;
            }
        } else if md.is_file() {
            out.push((path.to_path_buf(), name, false));
        }
        Ok(())
    }
    let mut out = Vec::new();
    for s in sources {
        let name = s.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| Error::Other(format!("can't pack {}", s.display())))?;
        walk(s, name, &mut out).map_err(other)?;
    }
    Ok(out)
}

/// Archive name for these sources: one item gives its own name (a file
/// without its extension), several give their folder's name.
pub fn archive_stem(sources: &[PathBuf]) -> String {
    match sources {
        [one] if one.is_dir() => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into()),
        [one] => one.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into()),
        many => many
            .first()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "archive".into()),
    }
}

/// Packs `sources` into a new archive next to the first one, through a
/// hidden temp file renamed at the end. Returns the archive's path.
pub fn compress(sources: &[PathBuf], out: Out, password: Option<&str>, state: &Mutex<State>, cancel: &AtomicBool, on_change: &dyn Fn()) -> Result<PathBuf, Error> {
    let first = sources.first().ok_or_else(|| Error::Other("nothing to compress".into()))?;
    let dir = first.parent().ok_or_else(|| Error::Other("no folder to write into".into()))?.to_path_buf();
    let items = gather(sources)?;
    let total: u64 = items.iter().filter(|i| !i.2).filter_map(|i| std::fs::metadata(&i.0).ok()).map(|m| m.len()).sum();
    let stem = archive_stem(sources);
    let tmp = crate::convert::temp_output(&dir, &stem, out.ext());
    let mut p = Progress { state, cancel, on_change, done: 0, total: Some(total), last: std::time::Instant::now() };
    let res = write_archive(&tmp, out, &items, password.filter(|_| out.takes_password()), &mut p);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("tar-tmp"));
        return Err(e);
    }
    let fin = crate::convert::unique_output(&dir, &stem, out.ext());
    std::fs::rename(&tmp, &fin).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::Other(format!("couldn't save {}: {e}", fin.display()))
    })?;
    Ok(fin)
}

/// Reads `path` into `w`, counting progress.
fn pump(p: &mut Progress, path: &Path, w: &mut dyn Write) -> Result<(), Error> {
    let mut f = File::open(path).map_err(other)?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(other)?;
        if n == 0 {
            return Ok(());
        }
        w.write_all(&buf[..n]).map_err(other)?;
        p.add(n as u64).map_err(other)?;
    }
}

/// A reader that counts progress, for writers that pull (7z, zstd).
/// Exactly `left` bytes of a file: a tar entry's size is written before its
/// data, so a file that changes meanwhile would misalign every later entry.
struct Exactly<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Exactly<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 && want > 0 {
            return Err(std::io::Error::other("a file got shorter while it was being compressed"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

struct Counting<'a, 'b> {
    inner: File,
    p: &'a mut Progress<'b>,
}

impl Read for Counting<'_, '_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.p.add(n as u64)?;
        Ok(n)
    }
}

fn write_archive(tmp: &Path, out: Out, items: &[(PathBuf, String, bool)], password: Option<&str>, p: &mut Progress) -> Result<(), Error> {
    let file = std::io::BufWriter::new(File::create(tmp).map_err(other)?);
    match out {
        Out::Zip => {
            let mut z = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
            for (path, name, dir) in items {
                if *dir {
                    z.add_directory(name.as_str(), opts).map_err(other)?;
                } else {
                    z.start_file(name.as_str(), opts).map_err(other)?;
                    pump(p, path, &mut z)?;
                }
            }
            z.finish().map_err(other)?.flush().map_err(other)
        }
        Out::SevenZ => {
            let mut w = sevenz_rust2::ArchiveWriter::new(file).map_err(other)?;
            if let Some(pw) = password {
                w.set_content_methods(vec![
                    sevenz_rust2::encoder_options::AesEncoderOptions::new(sevenz_rust2::Password::from(pw)).into(),
                    sevenz_rust2::EncoderMethod::LZMA2.into(),
                ]);
                w.set_encrypt_header(true);
            }
            for (path, name, dir) in items {
                let entry = sevenz_rust2::ArchiveEntry::from_path(path, name.trim_end_matches('/').to_string());
                if *dir {
                    w.push_archive_entry::<File>(entry, None).map_err(other)?;
                } else {
                    let r = Counting { inner: File::open(path).map_err(other)?, p };
                    w.push_archive_entry(entry, Some(r)).map_err(other)?;
                }
            }
            w.finish().map_err(other)?.flush().map_err(other)
        }
        Out::Tar => {
            let mut w = tar_into(file, items, p)?;
            w.flush().map_err(other)
        }
        Out::TarGz => {
            let gz = tar_into(flate2::write::GzEncoder::new(file, flate2::Compression::default()), items, p)?;
            gz.finish().map_err(other)?.flush().map_err(other)
        }
        Out::TarBz2 => {
            let bz = tar_into(bzip2::write::BzEncoder::new(file, bzip2::Compression::best()), items, p)?;
            bz.finish().map_err(other)?.flush().map_err(other)
        }
        Out::TarXz => {
            let xz = lzma_rust2::XzWriter::new(file, lzma_rust2::XzOptions::with_preset(6)).map_err(other)?;
            let xz = tar_into(xz, items, p)?;
            xz.finish().map_err(other)?.flush().map_err(other)
        }
        Out::TarZst => {
            // ruzstd's encoder pulls from a reader and only has its Fastest
            // level so far (the others are unimplemented): write the tar first,
            // then compress it.
            let plain = tmp.with_extension("tar-tmp");
            {
                let mut w = tar_into(std::io::BufWriter::new(File::create(&plain).map_err(other)?), items, p)?;
                w.flush().map_err(other)?;
            }
            let mut file = file;
            let tar = BufReader::new(File::open(&plain).map_err(other)?);
            // It panics if a read or write fails, such as on a full disk.
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ruzstd::encoding::compress(tar, &mut file, ruzstd::encoding::CompressionLevel::Fastest)
            }));
            let _ = std::fs::remove_file(&plain);
            done.map_err(|_| Error::Other("couldn't write the compressed file (is the disk full?)".into()))?;
            file.flush().map_err(other)
        }
    }
}

fn tar_into<W: Write>(w: W, items: &[(PathBuf, String, bool)], p: &mut Progress) -> Result<W, Error> {
    let mut b = tar::Builder::new(w);
    b.follow_symlinks(false);
    for (path, name, dir) in items {
        if *dir {
            b.append_dir(name.trim_end_matches('/'), path).map_err(other)?;
        } else {
            let mut h = tar::Header::new_gnu();
            let md = std::fs::metadata(path).map_err(other)?;
            h.set_metadata(&md);
            h.set_size(md.len());
            let r = Counting { inner: File::open(path).map_err(other)?, p };
            b.append_data(&mut h, name, Exactly { inner: r, left: md.len() }).map_err(other)?;
        }
    }
    b.into_inner().map_err(other)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pry-archive-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run_extract(path: &Path, format: Format, pw: Option<&str>) -> Result<(PathBuf, Report), Error> {
        let (st, ca, ch) = (Mutex::new(State::Probing), AtomicBool::new(false), Mutex::new(None));
        extract_all(path, format, pw, None, &st, &ca, &ch, &|| {})
    }

    #[test]
    fn tar_lines_parse() {
        let e = parse_tar_line("-rw-r--r--  0 0      0          20 Jun 26  2011 testdir/a b.txt").unwrap();
        assert_eq!((e.name.as_str(), e.size, e.dir, e.link), ("testdir/a b.txt", 20, false, false));
        let l = parse_tar_line("lrwxrwxrwx  0 0      0           0 Jun 24  2011 testlink -> test.txt").unwrap();
        assert_eq!((l.name.as_str(), l.link), ("testlink", true));
        assert!(parse_tar_line("drwxr-xr-x  0 0      0           0 Jun 26  2011 testdir").unwrap().dir);
        assert!(parse_tar_line("garbage").is_none());
    }

    #[test]
    fn a_file_that_shrinks_fails_the_tar() {
        let mut out = Vec::new();
        assert!(Exactly { inner: &b"abc"[..], left: 5 }.read_to_end(&mut out).is_err());
        // One that grew is cut at the size the entry was given.
        out.clear();
        Exactly { inner: &b"abcdef"[..], left: 3 }.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"abc");
    }

    #[test]
    fn a_damaged_7z_is_not_called_a_wrong_password() {
        let e = |had| seven_read_error("checksum verification failed".into(), had);
        assert!(matches!(e(false), Error::Other(_)));
        assert!(matches!(e(true), Error::WrongPassword));
        assert!(matches!(seven_read_error("password required".into(), false), Error::NeedPassword));
    }

    #[test]
    fn tar_errors_read_plainly() {
        let enc = classify_tar_error("foo.txt: Prefix found: Illegal byte sequence\ntar.exe: Error exit delayed from previous errors\n");
        assert!(matches!(enc, Error::Other(m) if m.contains("encrypted rar")));
        let other = classify_tar_error("tar.exe: Damaged archive\ntar.exe: Error exit delayed from previous errors\n");
        assert_eq!(other, Error::Other("Damaged archive".into()));
    }

    #[test]
    fn names() {
        assert_eq!(folder_name(Path::new(r"C:\a\photos.tar.gz")), "photos");
        assert_eq!(folder_name(Path::new(r"C:\a\x.ZIP")), "x");
        assert_eq!(folder_name(Path::new(r"C:\a\weird")), "weird (extracted)");
        assert_eq!(single_name(Path::new(r"C:\a\notes.txt.gz")), "notes.txt");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KB");
    }

    #[test]
    fn zip_round_trip_and_traversal_is_refused() {
        let d = tmp("zip");
        let zpath = d.join("t.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&zpath).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            w.add_directory("sub/", o).unwrap();
            w.start_file("sub/a.txt", o).unwrap();
            w.write_all(b"hello").unwrap();
            w.start_file("../evil.txt", o).unwrap();
            w.write_all(b"nope").unwrap();
            w.finish().unwrap();
        }
        let entries = list(&zpath, Format::Zip).unwrap();
        assert_eq!(entries.len(), 3);
        let (out, report) = run_extract(&zpath, Format::Zip, None).unwrap();
        assert_eq!(out, d.join("t"));
        assert_eq!(std::fs::read(out.join("sub").join("a.txt")).unwrap(), b"hello");
        assert_eq!(report.skipped, vec!["../evil.txt".to_string()]);
        assert!(!d.join("evil.txt").exists());
        // A second extraction gets a fresh folder.
        assert_eq!(run_extract(&zpath, Format::Zip, None).unwrap().0, d.join("t (1)"));
        // Preview pulls out one file.
        let p = extract_preview(&zpath, Format::Zip, "sub/a.txt", None).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"hello");
        clean_previews();
        assert!(!p.exists());
        // No hidden temp folder left behind.
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Times the listing of a zip with many entries (`cargo test -- --ignored
    /// --nocapture`).
    #[test]
    #[ignore]
    fn bench_zip_listing() {
        let path = tmp("many").join("many.zip");
        let mut w = zip::ZipWriter::new(File::create(&path).unwrap());
        for i in 0..20_000 {
            w.start_file(format!("f/{i}.txt"), zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&[7; 4000]).unwrap();
        }
        w.finish().unwrap();
        let t = std::time::Instant::now();
        assert_eq!(list(&path, Format::Zip).unwrap().len(), 20_000);
        println!("listed 20000 entries in {:?}", t.elapsed());
    }

    #[test]
    fn enter_in_the_password_field_does_not_open_the_selected_entry() {
        let entry = Entry { name: "a.txt".into(), size: 1, packed: None, dir: false, encrypted: true, link: false };
        let mut v = View::new(Format::Zip, vec![entry]);
        v.selected = Some(0);
        let ctx = egui::Context::default();
        let mut password = String::new();
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        let (mut go, mut open) = (false, None);
        for events in [vec![], vec![], vec![enter]] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
            let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                go = password_field(ui, Rect::from_min_size(Pos2::ZERO, Vec2::new(170.0, 20.0)), &mut password);
                open = v.ui(ui, Rect::from_min_max(Pos2::new(0.0, 30.0), screen.max), 1.0);
            });
            out.textures_delta.clear();
            if !go {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("archive-password")));
            }
        }
        assert!(go, "the Enter did reach the field");
        assert_eq!(open, None);
    }

    #[test]
    fn encrypted_zip_needs_the_right_password() {
        let d = tmp("zipaes");
        let zpath = d.join("s.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&zpath).unwrap());
            let o = zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "pw");
            w.start_file("secret.txt", o).unwrap();
            w.write_all(b"s3cret").unwrap();
            w.finish().unwrap();
        }
        assert!(list(&zpath, Format::Zip).unwrap()[0].encrypted);
        assert_eq!(run_extract(&zpath, Format::Zip, None).unwrap_err(), Error::NeedPassword);
        assert_eq!(run_extract(&zpath, Format::Zip, Some("nope")).unwrap_err(), Error::WrongPassword);
        let (out, _) = run_extract(&zpath, Format::Zip, Some("pw")).unwrap();
        assert_eq!(std::fs::read(out.join("secret.txt")).unwrap(), b"s3cret");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn tar_gz_skips_links_and_detects() {
        let d = tmp("targz");
        let path = d.join("t.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
            let mut b = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_size(3);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, "dir/x.txt", &b"abc"[..]).unwrap();
            let mut l = tar::Header::new_gnu();
            l.set_entry_type(tar::EntryType::Symlink);
            l.set_size(0);
            b.append_link(&mut l, "link", "/etc/passwd").unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        assert_eq!(Format::from_detected("gzip", &path), Some(Format::Tar(Comp::Gz)));
        let (out, report) = run_extract(&path, Format::Tar(Comp::Gz), None).unwrap();
        assert_eq!(std::fs::read(out.join("dir").join("x.txt")).unwrap(), b"abc");
        assert_eq!(report.skipped, vec!["link".to_string()]);
        assert!(!out.join("link").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn system_tar_takes_bracketed_names_literally() {
        let d = tmp("brackets");
        let path = d.join("t.tar");
        let mut b = tar::Builder::new(File::create(&path).unwrap());
        for (name, data) in [("a1.txt", &b"one"[..]), ("a[1].txt", &b"two"[..]), ("[x.txt", &b"three"[..])] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, name, data).unwrap();
        }
        b.into_inner().unwrap();
        for (name, data) in [("a[1].txt", "two"), ("[x.txt", "three"), ("a1.txt", "one")] {
            let out = d.join(format!("out-{data}"));
            std::fs::create_dir_all(&out).unwrap();
            let (st, ca, ch) = (Mutex::new(State::Probing), AtomicBool::new(false), Mutex::new(None));
            extract_into(&path, Format::System, &out, None, Some(name), None, &st, &ca, &ch, &|| {}).unwrap();
            assert_eq!(std::fs::read_to_string(out.join(name)).unwrap(), data, "{name}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn plain_gz_is_a_single_file() {
        let d = tmp("gz");
        let path = d.join("notes.txt.gz");
        let mut gz = flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
        gz.write_all(b"just text").unwrap();
        gz.finish().unwrap();
        assert_eq!(Format::from_detected("gzip", &path), Some(Format::Single(Comp::Gz)));
        let (out, _) = run_extract(&path, Format::Single(Comp::Gz), None).unwrap();
        assert_eq!(std::fs::read(out.join("notes.txt")).unwrap(), b"just text");
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn pack_dir(d: &Path) -> PathBuf {
        let src = d.join("folder");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), b"alpha").unwrap();
        std::fs::write(src.join("sub").join("b.bin"), vec![7u8; 100_000]).unwrap();
        src
    }

    fn run_compress(src: &Path, out: Out, pw: Option<&str>) -> PathBuf {
        let (st, ca) = (Mutex::new(State::Probing), AtomicBool::new(false));
        compress(&[src.to_path_buf()], out, pw, &st, &ca, &|| {}).unwrap()
    }

    #[test]
    fn every_output_format_round_trips() {
        for out in OUTS {
            let d = tmp(&format!("pack-{}", out.ext().replace('.', "-")));
            let src = pack_dir(&d);
            let archive = run_compress(&src, *out, None);
            assert_eq!(archive, d.join(format!("folder.{}", out.ext())), "{out:?}");
            let head = std::fs::read(&archive).unwrap();
            let found = crate::detect::detect(&head[..head.len().min(crate::detect::HEAD_LEN)], out.ext().rsplit('.').next().unwrap());
            let format = Format::from_detected(found.name, &archive).unwrap_or_else(|| panic!("{out:?} not readable: {found:?}"));
            let names: Vec<String> = list(&archive, format).unwrap().into_iter().filter(|e| !e.dir).map(|e| e.name).collect();
            assert!(names.iter().any(|n| n.ends_with("folder/a.txt")), "{out:?}: {names:?}");
            std::fs::remove_dir_all(&src).unwrap();
            let (back, _) = run_extract(&archive, format, None).unwrap();
            assert_eq!(std::fs::read(back.join("folder").join("a.txt")).unwrap(), b"alpha", "{out:?}");
            assert_eq!(std::fs::read(back.join("folder").join("sub").join("b.bin")).unwrap().len(), 100_000, "{out:?}");
            // A second archive never replaces the first.
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("a.txt"), b"x").unwrap();
            assert_eq!(run_compress(&src, *out, None), d.join(format!("folder (1).{}", out.ext())));
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn seven_z_with_password_hides_names_and_needs_it() {
        let d = tmp("pack-7z-aes");
        let src = pack_dir(&d);
        let archive = run_compress(&src, Out::SevenZ, Some("hunter2"));
        assert_eq!(list(&archive, Format::SevenZ).unwrap_err(), Error::NeedPassword);
        assert_eq!(run_extract(&archive, Format::SevenZ, None).unwrap_err(), Error::NeedPassword);
        assert!(run_extract(&archive, Format::SevenZ, Some("wrong")).is_err());
        let (back, _) = run_extract(&archive, Format::SevenZ, Some("hunter2")).unwrap();
        assert_eq!(std::fs::read(back.join("folder").join("a.txt")).unwrap(), b"alpha");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_name_filter_ignores_case_and_slash_direction() {
        let e = |name: &str| Entry { name: name.into(), size: 0, packed: None, dir: false, link: false, encrypted: false };
        let all = [e("Docs\\ReadMe.md"), e("src/main.rs")];
        assert_eq!(matching(&all, ""), [0, 1]);
        assert_eq!(matching(&all, "docs/readme"), [0]);
        assert!(matching(&all, "zip").is_empty());
    }

    #[test]
    fn out_names_parse() {
        assert_eq!(Out::parse("tgz"), Some(Out::TarGz));
        assert_eq!(Out::parse(".7Z"), Some(Out::SevenZ));
        assert_eq!(Out::parse("rar"), None, "pry never writes rar");
        assert_eq!(archive_stem(&[PathBuf::from(r"C:\a\photo.jpg")]), "photo");
    }
}