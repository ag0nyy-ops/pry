<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Archives (v0.4)

An archive opens as a list: size and path per entry, a header with the format, file count and total size. Windows has it from the `archives` branch.

## Reading

| Formats | Read by |
| --- | --- |
| zip (and jar, apk, ipa, cbz), 7z, tar, tar.gz / .bz2 / .xz / .zst, bare .gz / .bz2 / .xz / .zst | pry itself, pure-Rust crates (zip, sevenz-rust2, tar, flate2, bzip2, lzma-rust2, ruzstd) |
| rar (v4 and v5), cab, iso, cbr | Windows' own bsdtar (`System32\tar.exe`, libarchive), run as a process with an argument array |

- **pry never writes rar.** rar is extract-only, by design and by rar's licence.
- **Encrypted archives:**
  - zip (ZipCrypto and AES) and 7z (AES-256) ask for a password in the bar. A wrong one says so.
  - Encrypted rar can't be opened: libarchive doesn't decrypt rar, and pry says that plainly instead of asking for a password.
- A bare `.gz` (not a tar) is one entry, named without its extension.

## Extracting

`extract all` in the bar (or in the convert row) extracts next to the archive into a new folder named after it: `photos.tar.gz` → `photos/`, then `photos (1)/`. Progress, cancel, and "show in folder" use the converter's row. `pry --extract <archive> [--password pw]` does the same without a window.

Safety rules:

1. **Nothing escapes the folder.** Every entry name goes through `safepath::safe_join` (no `..`, no absolute paths, no drive letters or device names, no trailing dots). Entries that fail are skipped and reported. bsdtar is run without `-P`, so its own checks refuse the same things.
2. **Links are never created.** Symlinks and hard links in tar and zip are listed as `(link, not extracted)` and skipped. So are devices and fifos. rar, cab and iso go through Windows' tar.exe, which can't skip links, so they are deleted right after extraction.
3. **Nothing half-extracted.** Extraction goes into a hidden `.name.pry-<pid>.part` folder. It's renamed to the final name only after a clean finish, and deleted on failure or cancel.

## Previewing

Double-click (or Enter) on a file pulls just that entry into `%TEMP%\pry-preview\<pid>-<n>\` and opens it in pry. Any viewer works: images, text, media, a nested archive. `‹ archive.zip` in the bar goes back. Preview folders are deleted when pry quits.

## Bar

- `extract all`.
- A password field when the archive is encrypted (Enter extracts).
- Zoom works on the list like text (Ctrl+= / Ctrl+- / Ctrl+0).

## Compressing

**"Compress with pry"** is in Explorer's right-click menu for files and folders. On Windows 11 it's under "Show more options". It's registered under HKCU only (`HKCU\Software\Classes\*\shell\pry.compress` and `Directory\shell\pry.compress`), by `--register`, and removed by `--unregister`.

- Explorer runs the verb once per selected item. The resident pry gathers items that arrive within a second into one session, so selecting five files gives one archive.
- The window lists the items. The bar has `to zip 7z tar tar.gz tar.xz tar.zst tar.bz2` (the current one white), a password field for 7z only (optional), and `compress`. Progress, cancel and "show in folder" use the converter's row.
- **Formats written:**
  - **zip:** deflate, zip64 when needed.
  - **7z:** LZMA2. With a password: AES-256, and the file names are encrypted too, so nothing shows without it.
  - **tar:** plain, or with **gz**, **xz** (preset 6), **zst** or **bz2** (best). zst uses the pure-Rust encoder's only finished level, "fastest".
  - **rar is never written.**
- **Naming:** next to the first item. One folder → `folder.zip`. One file → `photo.zip`. Several items → named after their folder. Then `(1)`, `(2)`. Written to a hidden temp file and renamed at the end, so it never overwrites.
- Links (and other reparse points) inside folders are skipped, never followed, so packing can't pull in files from elsewhere or loop.
- Headless: `pry --compress <files or folders> --to <format> [--password pw]`.

Every format pry writes was checked against Windows' own bsdtar (`tar -tf`) as well as pry's reader.