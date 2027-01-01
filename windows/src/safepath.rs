// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Joins an archive entry name onto an extraction folder, rejecting anything
//! that would land outside it. Archives arrive in v0.4; the check lives here
//! now so it is tested in CI before any extraction code exists.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    Empty,
    Absolute,
    ParentDir,
    DriveOrDevice,
    ReservedName,
}

/// A file another file refers to (a model's buffers or materials): only one
/// beside it or below it, so opening a file can't reach another machine or
/// an unrelated file.
pub fn beside(file: &Path, name: &str) -> Option<PathBuf> {
    safe_join(file.parent()?, name).ok()
}

/// The most one zip entry may unpack to. A tiny file can claim many gigabytes.
pub const MAX_ENTRY_BYTES: u64 = 256 << 20;

/// Reads to the end, failing rather than filling memory on a zip bomb.
pub fn read_capped(r: impl std::io::Read) -> std::io::Result<Vec<u8>> {
    let mut v = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(r, MAX_ENTRY_BYTES + 1), &mut v)?;
    if v.len() as u64 > MAX_ENTRY_BYTES {
        return Err(std::io::Error::other("a part of the file is too big"));
    }
    Ok(v)
}

/// Returns `dest/entry` only if it stays inside `dest`. Entry names use `/`
/// or `\`, as archives from any OS may.
pub fn safe_join(dest: &Path, entry: &str) -> Result<PathBuf, Rejected> {
    if entry.trim_matches(['/', '\\']).is_empty() {
        return Err(Rejected::Empty);
    }
    if entry.starts_with('/') || entry.starts_with('\\') {
        return Err(Rejected::Absolute);
    }
    // "C:foo", "\\?\", "\\.\", alternate data streams: never allowed.
    if entry.contains(':') {
        return Err(Rejected::DriveOrDevice);
    }
    let mut out = dest.to_path_buf();
    for part in entry.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return Err(Rejected::ParentDir),
            _ => {}
        }
        // Windows trims trailing dots and spaces, so "..." or ".. " would
        // become ".." or collide with another name.
        let trimmed = part.trim_end_matches(['.', ' ']);
        if trimmed.is_empty() || trimmed != part {
            return Err(Rejected::ParentDir);
        }
        let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
        const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
        let numbered = (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit();
        if RESERVED.contains(&stem.as_str()) || numbered {
            return Err(Rejected::ReservedName);
        }
        out.push(part);
    }
    // Belt and braces: the result must only add normal components.
    let extra = out.strip_prefix(dest).map_err(|_| Rejected::ParentDir)?;
    if !extra.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(Rejected::ParentDir);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dest() -> PathBuf {
        PathBuf::from(r"D:\out")
    }

    #[test]
    fn normal_entries_are_joined() {
        assert_eq!(safe_join(&dest(), "a/b.txt"), Ok(PathBuf::from(r"D:\out\a\b.txt")));
        assert_eq!(safe_join(&dest(), r"a\b\c.bin"), Ok(PathBuf::from(r"D:\out\a\b\c.bin")));
        assert_eq!(safe_join(&dest(), "./a//b"), Ok(PathBuf::from(r"D:\out\a\b")));
        assert_eq!(safe_join(&dest(), "dir/"), Ok(PathBuf::from(r"D:\out\dir")));
    }

    #[test]
    fn traversal_is_rejected() {
        for bad in ["../evil", "a/../../evil", r"a\..\..\evil", "..", "a/..", "...", ".. /x", "a/b. "] {
            assert_eq!(safe_join(&dest(), bad), Err(Rejected::ParentDir), "{bad}");
        }
    }

    #[test]
    fn absolute_and_drive_paths_are_rejected() {
        assert_eq!(safe_join(&dest(), "/etc/passwd"), Err(Rejected::Absolute));
        assert_eq!(safe_join(&dest(), r"\Windows\x"), Err(Rejected::Absolute));
        assert_eq!(safe_join(&dest(), r"\\server\share\x"), Err(Rejected::Absolute));
        assert_eq!(safe_join(&dest(), r"C:\Windows\x"), Err(Rejected::DriveOrDevice));
        assert_eq!(safe_join(&dest(), "C:evil"), Err(Rejected::DriveOrDevice));
        assert_eq!(safe_join(&dest(), "file.txt:stream"), Err(Rejected::DriveOrDevice));
    }

    #[test]
    fn device_names_are_rejected() {
        for bad in ["CON", "nul.txt", "a/COM1", "lpt9.log", "AUX"] {
            assert_eq!(safe_join(&dest(), bad), Err(Rejected::ReservedName), "{bad}");
        }
        assert!(safe_join(&dest(), "console.txt").is_ok());
        assert!(safe_join(&dest(), "COM10").is_ok());
    }

    #[test]
    fn empty_is_rejected() {
        assert_eq!(safe_join(&dest(), ""), Err(Rejected::Empty));
        assert_eq!(safe_join(&dest(), "///"), Err(Rejected::Empty));
    }
}
