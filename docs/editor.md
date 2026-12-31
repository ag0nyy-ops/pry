<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Code editor (v0.7)

Text and code files open in pry's editor, **read-only**: up to 50 MB on Windows, 10 MB on macOS. That includes `.env` files, dotfiles and files with no extension. **Ctrl+Shift+E** switches to editing (Ctrl+E stays convert). Bigger files open in the memory-mapped text view, read-only and without shading.

## What it does, and doesn't

- **Buffer:** ropey.
- **Shading with tree-sitter** for Rust, Python, JavaScript/JSX, TypeScript/TSX, JSON, C, C++, Go, Java, C#, HTML, CSS, Bash, TOML, YAML, Ruby and Lua. Per STYLE.md it's black and white: keywords bright, types and functions a step down, strings mid grey, comments dim italic, punctuation darker. The shades are one table (`shade_for`).
- **Syntax errors only:** tree-sitter's own ERROR and MISSING nodes, underlined, with a count in the status line. **F8** jumps to the next one. Reparsing is incremental on each edit, and the first parse runs on a worker so big files open at once.
- **No** LSP, linting, extensions, autocomplete, file tree or tabs.
- **Find** (Ctrl+F, F3 / Shift+F3), **replace** (Ctrl+H while editing; outside editing Ctrl+H stays the hex view), **go to line** (Ctrl+G), **undo / redo** (Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z). Typing within a second is one undo step, and replace-all is one step.
- **Editing:**
  - Enter keeps the line's indent, and Tab indents (with a tab if the line uses tabs). Shift+Tab outdents.
  - Ctrl+Backspace and Ctrl+Delete work on words, and Ctrl+A selects all.
  - Ctrl+arrows move by word while editing; outside editing they still walk the folder.
  - Mouse: click, shift-click, drag and double-click a word.
- **Line endings and BOM are kept:** a CRLF file stays CRLF (Enter and paste use it, and Backspace removes `\r\n` as one), and a UTF-8 BOM stays.
- **Encodings are kept:** UTF-8, UTF-16 with a BOM, and older single-byte files (as Windows-1252). A character the file's encoding can't hold stops the save and says so. Anything that isn't text is read-only and is never written.
- **Config shading:** `.env`, ini-style files and dotfiles such as `.gitignore` shade keys and comments.
- **Secrets:** file contents are never logged, cached or sent anywhere. The temp file of an `.env` save is named `.env.pry-<pid>.tmp`, so a `.env*` ignore rule still covers it.
- A file looked at from inside an archive is read-only, since it is a temp copy.
- Pages, 3D models and other text files with their own viewer have `source` in the bar, which opens them here.
- **Atomic save** (Ctrl+S or `save`): written to `.name.pry-<pid>.tmp` next to the file, flushed to disk, then swapped in with `ReplaceFileW`, which keeps the original's ACL, attributes and creation time. A crash mid-save leaves the old file whole.
- **Unsaved changes are never lost silently.** Opening another file, walking the folder, the hex view, closing, quitting, going to the tray, or a file handed over from another launch first asks "Save changes to name?" (Yes saves, No discards, Cancel stays).
- Lines longer than 4000 characters are drawn up to that point, with "…".

## Bar and status

The bar shows zoom (Ctrl+= / Ctrl+- / Ctrl+0) and `edit`, which becomes `save` while editing. The status line at the bottom shows `Ln, Col · lines · language · N syntax errors (F8) · read-only / editing / editing, unsaved · last message`.

## macOS

`NSTextView` (TextKit 1, no wrapping), with every automatic correction, substitution and prediction off so files hold exactly what was typed. ⌘⇧E edits, ⌘S saves, ⌘F finds and replaces, ⌘E stays convert. Shading is by pattern (comments, strings, numbers, keywords, config keys) up to 300 KB; there are no syntax error marks. Atomic save keeps permissions, goes through symlinks and uses `FileManager.replaceItemAt`.
