// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! The code editor (v0.7). Spec: docs/editor.md.
//!
//! - A ropey buffer; files over 50 MB stay in the read-only text view.
//! - Saved in the encoding it was opened in (UTF-8, UTF-16, Windows-1252),
//!   with its line endings. Anything that isn't text is read-only.
//! - .env, ini-style and dotfiles get simple key and comment shading.
//! - Read-only until Ctrl+Shift+E (Ctrl+E stays convert).
//! - tree-sitter for shading and syntax errors only: no LSP, linting,
//!   extensions, autocomplete, file tree or tabs.
//! - Find and replace, go to line, undo and redo.
//! - Atomic save: a temp file next to the original, then ReplaceFileW, so a
//!   crash never leaves a half-written file and the file keeps its ACLs.
//! - Shading is grey levels and italics, per STYLE.md's black-and-white rule.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use eframe::egui::{self, text::LayoutJob, Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, TextFormat, Vec2};
use ropey::Rope;
use tree_sitter::{InputEdit, Language, Parser, Point, Query, QueryCursor, StreamingIterator, Tree};

use crate::text::{self, Encoding};

/// Bigger files open in the plain read-only view, without shading.
pub const MAX_EDIT_BYTES: u64 = 50 << 20;
const TAB: usize = 4;
/// Characters drawn per line; a minified file's 5 MB line is cut here.
const MAX_LINE_CHARS: usize = 4000;

// ---------------------------------------------------------------------------
// Languages

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Json,
    C,
    Cpp,
    Go,
    Java,
    CSharp,
    Html,
    Css,
    Bash,
    Toml,
    Yaml,
    Ruby,
    Lua,
}

impl Lang {
    pub fn from_ext(ext: &str) -> Option<Lang> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "rs" => Lang::Rust,
            "py" | "pyw" | "pyi" => Lang::Python,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "json" | "jsonc" | "jsonl" => Lang::Json,
            "c" | "h" => Lang::C,
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Lang::Cpp,
            "go" => Lang::Go,
            "java" => Lang::Java,
            "cs" => Lang::CSharp,
            "html" | "htm" | "xhtml" => Lang::Html,
            "css" | "scss" => Lang::Css,
            "sh" | "bash" | "zsh" => Lang::Bash,
            "toml" => Lang::Toml,
            "yaml" | "yml" => Lang::Yaml,
            "rb" => Lang::Ruby,
            "lua" => Lang::Lua,
            _ => return None,
        })
    }

    fn language(self) -> Language {
        match self {
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Json => tree_sitter_json::LANGUAGE.into(),
            Lang::C => tree_sitter_c::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::Java => tree_sitter_java::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::Html => tree_sitter_html::LANGUAGE.into(),
            Lang::Css => tree_sitter_css::LANGUAGE.into(),
            Lang::Bash => tree_sitter_bash::LANGUAGE.into(),
            Lang::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            Lang::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Lang::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            Lang::Lua => tree_sitter_lua::LANGUAGE.into(),
        }
    }

    /// Highlight queries; C++ and TypeScript extend their parent language's.
    fn query(self) -> String {
        match self {
            Lang::Rust => tree_sitter_rust::HIGHLIGHTS_QUERY.into(),
            Lang::Python => tree_sitter_python::HIGHLIGHTS_QUERY.into(),
            Lang::JavaScript => format!("{}\n{}", tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY),
            Lang::TypeScript => format!("{}\n{}", tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY),
            Lang::Tsx => format!("{}\n{}\n{}", tree_sitter_javascript::HIGHLIGHT_QUERY, tree_sitter_javascript::JSX_HIGHLIGHT_QUERY, tree_sitter_typescript::HIGHLIGHTS_QUERY),
            Lang::Json => tree_sitter_json::HIGHLIGHTS_QUERY.into(),
            Lang::C => tree_sitter_c::HIGHLIGHT_QUERY.into(),
            Lang::Cpp => format!("{}\n{}", tree_sitter_c::HIGHLIGHT_QUERY, tree_sitter_cpp::HIGHLIGHT_QUERY),
            Lang::Go => tree_sitter_go::HIGHLIGHTS_QUERY.into(),
            Lang::Java => tree_sitter_java::HIGHLIGHTS_QUERY.into(),
            Lang::CSharp => tree_sitter_c_sharp::HIGHLIGHTS_QUERY.into(),
            Lang::Html => tree_sitter_html::HIGHLIGHTS_QUERY.into(),
            Lang::Css => tree_sitter_css::HIGHLIGHTS_QUERY.into(),
            Lang::Bash => tree_sitter_bash::HIGHLIGHT_QUERY.into(),
            Lang::Toml => tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(),
            Lang::Yaml => tree_sitter_yaml::HIGHLIGHTS_QUERY.into(),
            Lang::Ruby => tree_sitter_ruby::HIGHLIGHTS_QUERY.into(),
            Lang::Lua => tree_sitter_lua::HIGHLIGHTS_QUERY.into(),
        }
    }
}

/// How a capture is drawn: grey level and italics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub grey: u8,
    pub italic: bool,
}

const PLAIN: Shade = Shade { grey: 205, italic: false };

/// Grey levels for highlight capture names (STYLE.md: black and white only).
pub fn shade_for(capture: &str) -> Shade {
    let head = capture.split('.').next().unwrap_or("");
    match head {
        "keyword" | "conditional" | "repeat" | "include" | "exception" | "storageclass" => Shade { grey: 255, italic: false },
        "type" | "constructor" | "tag" => Shade { grey: 236, italic: false },
        "function" | "method" => Shade { grey: 228, italic: false },
        "string" | "character" | "escape" => Shade { grey: 160, italic: false },
        "number" | "float" | "boolean" | "constant" => Shade { grey: 190, italic: false },
        "comment" => Shade { grey: 118, italic: true },
        "punctuation" | "operator" | "delimiter" => Shade { grey: 145, italic: false },
        "attribute" | "property" | "label" | "namespace" | "module" => Shade { grey: 215, italic: true },
        _ => PLAIN,
    }
}

/// Line-based shading for config files that have no tree-sitter grammar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plain {
    /// .env files: `KEY=value`, `#` comments.
    Env,
    /// ini, cfg, properties, .gitconfig and friends.
    Conf,
}

impl Plain {
    pub fn label(self) -> &'static str {
        match self {
            Plain::Env => "env",
            Plain::Conf => "config",
        }
    }

    /// Spans for one line, as byte offsets within it. Only shading: the text
    /// is never parsed or kept anywhere.
    fn spans(self, line: &str) -> Vec<(usize, usize, Shade)> {
        let t = line.trim_start();
        let lead = line.len() - t.len();
        let end = line.trim_end_matches(['\r', '\n']).len();
        if t.starts_with('#') || (self == Plain::Conf && t.starts_with(';')) {
            return vec![(lead, end, shade_for("comment"))];
        }
        if self == Plain::Conf && t.starts_with('[') {
            return vec![(lead, end, shade_for("keyword"))];
        }
        let Some(eq) = line.find('=') else { return Vec::new() };
        vec![(lead, eq, shade_for("type")), (eq, eq + 1, shade_for("operator")), (eq + 1, end.max(eq + 1), shade_for("string"))]
    }
}

/// Picks shading from the file's name: dotfiles have no extension to go by.
pub fn kind_of(path: &Path) -> (Option<Lang>, Option<Plain>) {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if name == ".env" || name.starts_with(".env.") || ext == "env" {
        return (None, Some(Plain::Env));
    }
    match name.as_str() {
        ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zprofile" | ".zshenv" => return (Some(Lang::Bash), None),
        "gemfile" | "rakefile" | "podfile" | "brewfile" => return (Some(Lang::Ruby), None),
        "cargo.lock" | "pipfile" => return (Some(Lang::Toml), None),
        ".babelrc" | ".eslintrc" | ".prettierrc" => return (Some(Lang::Json), None),
        ".gitignore" | ".dockerignore" | ".gitattributes" | ".gitconfig" | ".npmrc" | ".editorconfig" | "dockerfile" | "makefile" => return (None, Some(Plain::Conf)),
        _ => {}
    }
    if matches!(ext.as_str(), "ini" | "cfg" | "conf" | "properties") {
        return (None, Some(Plain::Conf));
    }
    (Lang::from_ext(&ext), None)
}

struct Syntax {
    lang: Lang,
    parser: Parser,
    tree: Option<Tree>,
    query: Option<Query>,
    shades: Vec<Shade>,
    /// Byte ranges of ERROR and MISSING nodes, in order.
    errors: Vec<Range<usize>>,
    /// The first parse runs on a worker for big files.
    pending: Option<Receiver<Option<Tree>>>,
    /// Edits made while it runs, applied to its tree when it arrives.
    queued: Vec<InputEdit>,
    stale: bool,
}

impl Syntax {
    fn new(lang: Lang, text: String) -> Option<Syntax> {
        let mut parser = Parser::new();
        parser.set_language(&lang.language()).ok()?;
        let query = Query::new(&lang.language(), &lang.query()).ok();
        let shades = query.as_ref().map(|q| q.capture_names().iter().map(|n| shade_for(n)).collect()).unwrap_or_default();
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("parse".into())
            .spawn(move || {
                let mut p = Parser::new();
                let tree = p.set_language(&lang.language()).ok().and_then(|_| p.parse(&text, None));
                let _ = tx.send(tree);
            })
            .ok()?;
        Some(Syntax { lang, parser, tree: None, query, shades, errors: Vec::new(), pending: Some(rx), queued: Vec::new(), stale: false })
    }

    fn collect_errors(&mut self) {
        self.errors.clear();
        let Some(tree) = &self.tree else { return };
        if !tree.root_node().has_error() {
            return;
        }
        let mut cursor = tree.walk();
        let mut down = true;
        loop {
            let n = cursor.node();
            if down && (n.is_error() || n.is_missing()) {
                // A MISSING node has no width; give it one character.
                let r = n.byte_range();
                self.errors.push(r.start..r.end.max(r.start + 1));
                if self.errors.len() >= 1000 {
                    return;
                }
                down = false;
            }
            if down && n.has_error() && cursor.goto_first_child() {
                continue;
            }
            if cursor.goto_next_sibling() {
                down = true;
                continue;
            }
            if !cursor.goto_parent() {
                return;
            }
            down = false;
        }
    }
}

// ---------------------------------------------------------------------------
// Edits and undo

#[derive(Clone, Debug)]
struct Change {
    at: usize,
    removed: String,
    inserted: String,
    before: (usize, Option<usize>),
    after: (usize, Option<usize>),
}

pub struct Find {
    pub query: String,
    pub replace: String,
    pub replacing: bool,
    focus: bool,
}

pub struct Editor {
    rope: Rope,
    pub path: PathBuf,
    /// The file can be edited at all (UTF-8, not over the limit).
    pub editable: bool,
    /// Editing is switched on (Ctrl+Shift+E).
    pub editing: bool,
    pub dirty: bool,
    encoding: Encoding,
    plain: Option<Plain>,
    newline: &'static str,
    cursor: usize,
    anchor: Option<usize>,
    goal_col: Option<usize>,
    top: usize,
    /// Lines that fit in the window, as last drawn.
    rows: usize,
    scroll_px: f32,
    left_cols: usize,
    undo: Vec<Change>,
    redo: Vec<Change>,
    last_typing: Option<std::time::Instant>,
    syntax: Option<Syntax>,
    pub find: Option<Find>,
    pub goto: Option<String>,
    goto_focus: bool,
    pub message: Option<String>,
    /// Size and time on disk as last read or saved, to notice another
    /// program's changes.
    stamp: Option<Stamp>,
    /// An egui id for keyboard focus.
    id: egui::Id,
}

impl Editor {
    pub fn open(path: &Path) -> Result<Editor, String> {
        // Taken before the read, so a write during it counts as a change.
        let stamp = stamp(path);
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let (lang, plain) = kind_of(path);
        let mut e = Editor::from_bytes(path, &bytes, lang);
        e.plain = plain;
        e.stamp = stamp;
        Ok(e)
    }

    pub fn from_bytes(path: &Path, bytes: &[u8], lang: Option<Lang>) -> Editor {
        let (text, encoding, editable, message) = match text::decode(bytes) {
            Some((s, enc)) => (s, enc, true, None),
            None => (String::from_utf8_lossy(bytes).into_owned(), Encoding::Utf8, false, Some("not a text encoding pry can write, so read-only".to_string())),
        };
        let crlf = text.matches("\r\n").count();
        let lf = text.matches('\n').count();
        let newline = if crlf * 2 > lf { "\r\n" } else { "\n" };
        let syntax = lang.and_then(|l| Syntax::new(l, text.clone()));
        Editor {
            rope: Rope::from_str(&text),
            path: path.to_path_buf(),
            editable,
            editing: false,
            dirty: false,
            encoding,
            plain: None,
            newline,
            cursor: 0,
            anchor: None,
            goal_col: None,
            top: 0,
            rows: 20,
            scroll_px: 0.0,
            left_cols: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            last_typing: None,
            syntax,
            find: None,
            goto: None,
            goto_focus: false,
            message,
            stamp: None,
            id: egui::Id::unique(("editor", path.to_path_buf())),
        }
    }

    #[cfg(test)]
    pub fn insert_for_test(&mut self, s: &str) {
        self.rope.insert(0, s);
        self.dirty = true;
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn lang(&self) -> Option<Lang> {
        self.syntax.as_ref().map(|s| s.lang)
    }

    pub fn error_count(&self) -> usize {
        self.syntax.as_ref().map(|s| s.errors.len()).unwrap_or(0)
    }

    pub fn lines(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn toggle_editing(&mut self) {
        if !self.editable {
            self.message = Some("this file can't be edited here".into());
            return;
        }
        self.editing = !self.editing;
    }

    fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.cursor).then(|| a.min(self.cursor)..a.max(self.cursor))
    }

    /// Replaces `range` (chars) with `text`, recording undo.
    fn replace(&mut self, range: Range<usize>, text: &str, group: bool) {
        let removed = self.rope.slice(range.clone()).to_string();
        let before = (self.cursor, self.anchor);
        self.raw_replace(range.start, &removed, text);
        self.cursor = range.start + text.chars().count();
        self.anchor = None;
        self.goal_col = None;
        let change = Change { at: range.start, removed, inserted: text.to_string(), before, after: (self.cursor, None) };
        // Typing within a second joins the previous change, if adjacent.
        let joined = group
            && self.last_typing.is_some_and(|t| t.elapsed().as_millis() < 1000)
            && self.undo.last().is_some_and(|l| l.at + l.inserted.chars().count() == change.at && change.removed.is_empty() && !text.contains('\n'));
        if joined {
            let last = self.undo.last_mut().unwrap();
            last.inserted.push_str(text);
            last.after = change.after;
        } else {
            self.undo.push(change);
        }
        self.last_typing = group.then(std::time::Instant::now);
        self.redo.clear();
        self.dirty = true;
    }

    /// The rope edit plus the tree-sitter edit, without undo bookkeeping.
    fn raw_replace(&mut self, at: usize, removed: &str, inserted: &str) {
        let start_byte = self.rope.char_to_byte(at);
        let old_end_byte = start_byte + removed.len();
        let point = |rope: &Rope, b: usize| {
            let row = rope.byte_to_line(b);
            Point { row, column: b - rope.line_to_byte(row) }
        };
        let start_position = point(&self.rope, start_byte);
        let old_end_position = point(&self.rope, old_end_byte.min(self.rope.len_bytes()));
        self.rope.remove(at..at + removed.chars().count());
        self.rope.insert(at, inserted);
        let new_end_byte = start_byte + inserted.len();
        let new_end_position = point(&self.rope, new_end_byte);
        if let Some(s) = &mut self.syntax {
            let edit = InputEdit { start_byte, old_end_byte, new_end_byte, start_position, old_end_position, new_end_position };
            if let Some(t) = &mut s.tree {
                t.edit(&edit);
            } else if s.pending.is_some() {
                s.queued.push(edit);
            }
            s.stale = true;
        }
    }

    pub fn undo(&mut self) {
        if let Some(c) = self.undo.pop() {
            self.raw_replace(c.at, &c.inserted, &c.removed);
            (self.cursor, self.anchor) = c.before;
            self.redo.push(c);
            self.dirty = true;
            self.last_typing = None;
        }
    }

    pub fn redo(&mut self) {
        if let Some(c) = self.redo.pop() {
            self.raw_replace(c.at, &c.removed, &c.inserted);
            (self.cursor, self.anchor) = c.after;
            self.undo.push(c);
            self.dirty = true;
        }
    }

    fn reparse(&mut self) {
        let Some(s) = &mut self.syntax else { return };
        if let Some(rx) = &s.pending {
            match rx.try_recv() {
                Ok(tree) => {
                    s.tree = tree;
                    s.pending = None;
                    // Catch the tree up, so the reparse below is incremental:
                    // a full parse of a big file here would freeze the window.
                    for e in s.queued.drain(..) {
                        if let Some(t) = &mut s.tree {
                            t.edit(&e);
                        }
                    }
                    s.collect_errors();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => s.pending = None,
            }
        }
        if s.stale || (s.tree.is_none() && s.pending.is_none()) {
            let rope = &self.rope;
            let mut read = |byte: usize, _: Point| -> &[u8] {
                if byte >= rope.len_bytes() {
                    return &[];
                }
                let (chunk, start, _, _) = rope.chunk_at_byte(byte);
                &chunk.as_bytes()[byte - start..]
            };
            s.tree = s.parser.parse_with_options(&mut read, s.tree.as_ref(), None);
            s.stale = false;
            s.collect_errors();
        }
    }

    // -----------------------------------------------------------------------
    // Saving

    /// Whether the file was changed or deleted by something else since it
    /// was read or saved.
    pub fn changed_on_disk(&self) -> bool {
        self.stamp.is_some() && stamp(&self.path) != self.stamp
    }

    /// Writes a temp file next to the original, then swaps it in with
    /// ReplaceFileW (which keeps the original's ACL and attributes); a new
    /// file is renamed into place.
    pub fn save(&mut self) -> Result<(), String> {
        if !self.editable {
            return Err("this file is read-only here".into());
        }
        // Save through a symlink, not over it.
        let target = match std::fs::symlink_metadata(&self.path) {
            Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(&self.path).map_err(|e| e.to_string())?,
            _ => self.path.clone(),
        };
        let bytes = text::encode(self.rope.chunks(), self.encoding)?;
        let dir = target.parent().ok_or("the file has no folder")?;
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = dir.join(temp_name(&name));
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp).map_err(|e| format!("couldn't write next to the file: {e}"))?;
            if let Err(e) = f.write_all(&bytes).and_then(|_| f.sync_all()) {
                drop(f);
                let _ = std::fs::remove_file(&tmp);
                return Err(e.to_string());
            }
        }
        let res = if target.exists() { replace_file(&target, &tmp) } else { std::fs::rename(&tmp, &target).map_err(|e| e.to_string()) };
        if let Err(e) = res {
            if target.exists() {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
            // ReplaceFileW can fail after the original is gone, which leaves
            // the temp file as the only copy: never delete it then.
            std::fs::rename(&tmp, &target).map_err(|_| format!("{e}. Your text is in {}", tmp.display()))?;
        }
        self.stamp = stamp(&self.path);
        self.dirty = false;
        self.message = Some("saved".into());
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Navigation helpers

    fn line_of(&self, c: usize) -> usize {
        self.rope.char_to_line(c.min(self.rope.len_chars()))
    }

    /// Characters in line `l`, without its line break.
    fn line_len(&self, l: usize) -> usize {
        let line = self.rope.line(l);
        let mut n = line.len_chars();
        let mut chars = line.chars_at(n);
        while n > 0 {
            match chars.prev() {
                Some('\n') | Some('\r') => n -= 1,
                _ => break,
            }
        }
        n
    }

    fn col_of(&self, c: usize) -> usize {
        c - self.rope.line_to_char(self.line_of(c))
    }

    fn move_to(&mut self, c: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = c.min(self.rope.len_chars());
    }

    fn word_bound(&self, from: usize, dir: i32) -> usize {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let len = self.rope.len_chars();
        let mut i = from.min(len);
        if dir < 0 {
            while i > 0 && !is_word(self.rope.char(i - 1)) {
                i -= 1;
            }
            while i > 0 && is_word(self.rope.char(i - 1)) {
                i -= 1;
            }
        } else {
            while i < len && !is_word(self.rope.char(i)) {
                i += 1;
            }
            while i < len && is_word(self.rope.char(i)) {
                i += 1;
            }
        }
        i
    }

    pub fn goto_line(&mut self, line: usize) {
        let l = line.saturating_sub(1).min(self.lines().saturating_sub(1));
        self.move_to(self.rope.line_to_char(l), false);
        self.top = l.saturating_sub(5);
    }

    /// The next (or previous) match of `q` from the cursor, wrapping.
    pub fn find_next(&mut self, q: &str, back: bool) -> bool {
        if q.is_empty() {
            return false;
        }
        let text = self.rope.to_string();
        let cur = self.rope.char_to_byte(self.cursor);
        let hit = if back {
            let before = self.selection().map(|r| self.rope.char_to_byte(r.start)).unwrap_or(cur);
            text[..before].rfind(q).or_else(|| text.rfind(q))
        } else {
            text[cur..].find(q).map(|i| i + cur).or_else(|| text.find(q))
        };
        match hit {
            Some(b) => {
                let start = self.rope.byte_to_char(b);
                self.anchor = Some(start);
                self.cursor = start + q.chars().count();
                let l = self.line_of(start);
                if l < self.top || l >= self.top + self.rows {
                    self.top = l.saturating_sub(5.min(self.rows / 2));
                }
                true
            }
            None => {
                self.message = Some(format!("\"{q}\" isn't in the file"));
                false
            }
        }
    }

    pub fn replace_one(&mut self, q: &str, with: &str) {
        let selected = self.selection().map(|r| self.rope.slice(r.clone()).to_string());
        if selected.as_deref() == Some(q) {
            let r = self.selection().unwrap();
            self.replace(r, with, false);
        }
        self.find_next(q, false);
    }

    pub fn replace_all(&mut self, q: &str, with: &str) -> usize {
        if q.is_empty() {
            return 0;
        }
        let text = self.rope.to_string();
        let n = text.matches(q).count();
        if n > 0 {
            let new = text.replace(q, with);
            let len = self.rope.len_chars();
            self.replace(0..len, &new, false);
            self.cursor = 0;
        }
        self.message = Some(format!("replaced {n}"));
        n
    }

    pub fn next_error(&mut self) {
        let Some(s) = &self.syntax else { return };
        let cur = self.rope.char_to_byte(self.cursor);
        let next = s.errors.iter().find(|r| r.start > cur).or(s.errors.first()).cloned();
        match next {
            Some(r) => {
                let c = self.rope.byte_to_char(r.start.min(self.rope.len_bytes()));
                self.move_to(c, false);
                let l = self.line_of(c);
                self.top = l.saturating_sub(5);
            }
            None => self.message = Some("no syntax errors".into()),
        }
    }

    // -----------------------------------------------------------------------
    // Input

    fn handle_keys(&mut self, ui: &egui::Ui, visible: usize) {
        let events = ui.input(|i| i.events.clone());
        let edit = self.editing && self.editable;
        for ev in events {
            match ev {
                egui::Event::Text(_) if !edit => {
                    self.message = Some(if self.editable { "press edit to type" } else { "read-only" }.into());
                }
                egui::Event::Text(t) if edit => {
                    let r = self.selection().unwrap_or(self.cursor..self.cursor);
                    self.replace(r, &t, true);
                }
                egui::Event::Paste(t) if edit => {
                    let r = self.selection().unwrap_or(self.cursor..self.cursor);
                    let t = if self.newline == "\r\n" { t.replace("\r\n", "\n").replace('\n', "\r\n") } else { t.replace("\r\n", "\n") };
                    self.replace(r, &t, false);
                }
                egui::Event::Copy => {
                    if let Some(r) = self.selection() {
                        ui.ctx().copy_text(self.rope.slice(r).to_string());
                    }
                }
                egui::Event::Cut => {
                    if let Some(r) = self.selection() {
                        ui.ctx().copy_text(self.rope.slice(r.clone()).to_string());
                        if edit {
                            self.replace(r, "", false);
                        }
                    }
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers, visible, edit),
                _ => {}
            }
        }
    }

    fn key(&mut self, key: Key, m: Modifiers, visible: usize, edit: bool) {
        let (shift, ctrl) = (m.shift, m.command);
        let line = self.line_of(self.cursor);
        let col = self.col_of(self.cursor);
        match key {
            Key::ArrowLeft => {
                let to = if !shift && self.selection().is_some() { self.selection().unwrap().start } else if ctrl { self.word_bound(self.cursor, -1) } else { self.cursor.saturating_sub(1) };
                self.move_to(to, shift);
                self.goal_col = None;
            }
            Key::ArrowRight => {
                let to = if !shift && self.selection().is_some() { self.selection().unwrap().end } else if ctrl { self.word_bound(self.cursor, 1) } else { self.cursor + 1 };
                self.move_to(to, shift);
                self.goal_col = None;
            }
            Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown => {
                let step = match key {
                    Key::ArrowUp => -1,
                    Key::ArrowDown => 1,
                    Key::PageUp => -(visible as i64),
                    _ => visible as i64,
                };
                let goal = *self.goal_col.get_or_insert(col);
                let l = (line as i64 + step).clamp(0, self.lines() as i64 - 1) as usize;
                let c = self.rope.line_to_char(l) + goal.min(self.line_len(l));
                self.move_to(c, shift);
                self.goal_col = Some(goal);
            }
            Key::Home => {
                let to = if ctrl { 0 } else { self.rope.line_to_char(line) };
                self.move_to(to, shift);
            }
            Key::End => {
                let to = if ctrl { self.rope.len_chars() } else { self.rope.line_to_char(line) + self.line_len(line) };
                self.move_to(to, shift);
            }
            Key::A if ctrl => {
                self.anchor = Some(0);
                self.cursor = self.rope.len_chars();
            }
            Key::Z if ctrl && shift && edit => self.redo(),
            Key::Z if ctrl && edit => self.undo(),
            Key::Y if ctrl && edit => self.redo(),
            Key::F if ctrl => {
                let seed = self.selection().map(|r| self.rope.slice(r).to_string()).filter(|s| !s.contains('\n'));
                let f = self.find.get_or_insert(Find { query: String::new(), replace: String::new(), replacing: false, focus: true });
                if let Some(s) = seed {
                    f.query = s;
                }
                f.focus = true;
            }
            Key::H if ctrl && edit => {
                let f = self.find.get_or_insert(Find { query: String::new(), replace: String::new(), replacing: true, focus: true });
                f.replacing = true;
                f.focus = true;
            }
            Key::G if ctrl => {
                self.goto = Some(String::new());
                self.goto_focus = true;
            }
            Key::F3 => {
                if let Some(q) = self.find.as_ref().map(|f| f.query.clone()) {
                    self.find_next(&q, shift);
                }
            }
            Key::F8 => self.next_error(),
            Key::Escape => {
                self.find = None;
                self.goto = None;
                self.anchor = None;
            }
            Key::Backspace if edit => {
                let r = match self.selection() {
                    Some(r) => r,
                    None if ctrl => self.word_bound(self.cursor, -1)..self.cursor,
                    // A CRLF goes as one.
                    None if self.cursor >= 2 && self.rope.slice(self.cursor - 2..self.cursor) == "\r\n" => self.cursor - 2..self.cursor,
                    None => self.cursor.saturating_sub(1)..self.cursor,
                };
                if !r.is_empty() {
                    self.replace(r, "", false);
                }
            }
            Key::Delete if edit => {
                let len = self.rope.len_chars();
                let r = match self.selection() {
                    Some(r) => r,
                    None if ctrl => self.cursor..self.word_bound(self.cursor, 1),
                    None if self.cursor + 2 <= len && self.rope.slice(self.cursor..self.cursor + 2) == "\r\n" => self.cursor..self.cursor + 2,
                    None => self.cursor..(self.cursor + 1).min(len),
                };
                if !r.is_empty() {
                    self.replace(r, "", false);
                }
            }
            Key::Enter if edit => {
                // Keep the current line's indentation.
                let start = self.rope.line_to_char(line);
                let indent: String = self.rope.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').take(col).collect();
                let _ = start;
                let r = self.selection().unwrap_or(self.cursor..self.cursor);
                let text = format!("{}{indent}", self.newline);
                self.replace(r, &text, false);
            }
            Key::Tab if edit => {
                let uses_tabs = self.rope.line(line).chars().next() == Some('\t');
                if shift {
                    let start = self.rope.line_to_char(line);
                    let n = self.rope.line(line).chars().take(TAB).take_while(|c| *c == ' ').count();
                    let n = if n == 0 && self.rope.line(line).chars().next() == Some('\t') { 1 } else { n };
                    if n > 0 {
                        let keep = self.cursor;
                        self.replace(start..start + n, "", false);
                        self.cursor = keep.saturating_sub(n).max(start);
                    }
                } else {
                    let r = self.selection().unwrap_or(self.cursor..self.cursor);
                    self.replace(r, if uses_tabs { "\t" } else { "    " }, false);
                }
            }
            _ => {}
        }
        // Keep the cursor on screen.
        let l = self.line_of(self.cursor);
        if l < self.top {
            self.top = l;
        } else if l >= self.top + visible {
            self.top = l + 1 - visible;
        }
    }

    // -----------------------------------------------------------------------
    // Drawing

    /// Shades for the visible byte range: (start, end, shade), later ones
    /// drawn over earlier ones.
    fn spans(&self, range: Range<usize>) -> Vec<(usize, usize, Shade)> {
        // An empty first line asks for 0..0, and tree-sitter reads an end of 0
        // as the end of the file: every frame would shade the whole file.
        if range.is_empty() {
            return Vec::new();
        }
        if let Some(p) = self.plain {
            let mut out = Vec::new();
            let mut l = self.rope.byte_to_line(range.start);
            while l < self.rope.len_lines() {
                let start = self.rope.line_to_byte(l);
                if start >= range.end {
                    break;
                }
                let line: String = self.rope.line(l).chars().take(MAX_LINE_CHARS).collect();
                out.extend(p.spans(&line).into_iter().map(|(a, b, s)| (start + a, start + b, s)));
                l += 1;
            }
            return out;
        }
        let Some(s) = &self.syntax else { return Vec::new() };
        let (Some(tree), Some(q)) = (&s.tree, &s.query) else { return Vec::new() };
        let rope = &self.rope;
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(range);
        let text = |n: tree_sitter::Node| std::iter::once(rope.byte_slice(n.byte_range()).to_string().into_bytes());
        let mut out = Vec::new();
        let mut caps = cursor.captures(q, tree.root_node(), text);
        while let Some((m, i)) = caps.next() {
            let c = m.captures()[*i];
            if let Some(sh) = s.shades.get(c.index as usize) {
                if *sh != PLAIN {
                    out.push((c.node.start_byte(), c.node.end_byte(), *sh));
                }
            }
        }
        out
    }

    /// Draws the editor and handles its input. `zoom` scales the font.
    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, zoom: f32) {
        self.reparse();
        let font = FontId::monospace(13.0 * zoom);
        let row_h = ui.fonts_mut(|f| f.row_height(&font)).ceil() + 2.0;
        let glyph = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        let mut body = rect.shrink2(Vec2::new(8.0, 4.0));

        // Find, replace and go-to bars sit on top of the text. Asked before
        // they run: Enter drops their field's focus, and the same Enter must
        // not then land in the text, over the match it just selected.
        let in_bar = ui.memory(|m| m.focused().is_some_and(|f| f != self.id));
        body.min.y += self.bars(ui, body);
        let status_h = row_h + 4.0;
        let text_rect = Rect::from_min_max(body.min, Pos2::new(body.max.x, body.max.y - status_h));
        let visible = ((text_rect.height() / row_h).floor() as usize).max(1);
        self.rows = visible;

        let resp = ui.interact(text_rect, self.id, Sense::click_and_drag());
        if resp.clicked() || resp.drag_started() || ui.memory(|m| m.focused().is_none()) {
            resp.request_focus();
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(self.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        let focused = ui.memory(|m| m.focused().is_none() || m.has_focus(self.id));
        if focused && !in_bar {
            self.handle_keys(ui, visible);
        }
        // Wheel scrolls.
        if resp.hovered() {
            self.scroll_px -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let whole = (self.scroll_px / row_h).trunc();
        self.scroll_px -= whole * row_h;
        let max_top = self.lines().saturating_sub(visible / 2);
        self.top = ((self.top as i64 + whole as i64).max(0) as usize).min(max_top);

        let digits = (self.lines().max(1) as f64).log10().floor() as usize + 1;
        let gutter = glyph * (digits.max(3) as f32 + 2.0);
        let text_x = text_rect.min.x + gutter;

        // Mouse: click places the cursor, drag selects, double-click a word.
        if let Some(p) = resp.interact_pointer_pos() {
            let l = (self.top + ((p.y - text_rect.min.y) / row_h).max(0.0) as usize).min(self.lines() - 1);
            let disp = ((p.x - text_x) / glyph).round().max(0.0) as usize + self.left_cols;
            let c = self.rope.line_to_char(l) + self.display_to_col(l, disp);
            if resp.double_clicked() {
                self.anchor = Some(self.word_bound((c + 1).min(self.rope.len_chars()), -1));
                self.cursor = self.word_bound(c, 1);
            } else if resp.drag_started() || resp.clicked() {
                let shift = ui.input(|i| i.modifiers.shift);
                self.move_to(c, shift);
            } else if resp.dragged() {
                self.anchor.get_or_insert(self.cursor);
                self.cursor = c;
            }
            self.goal_col = None;
        }

        // Horizontal: keep the cursor column in view.
        // No line is drawn past this, and a zero glyph width (no font) must
        // not overflow the sums below.
        let cols_visible = (((text_rect.width() - gutter) / glyph).floor() as usize).clamp(8, MAX_LINE_CHARS);
        let cur_line = self.line_of(self.cursor);
        let cur_disp = self.col_to_display(cur_line, self.col_of(self.cursor));
        if cur_disp < self.left_cols {
            self.left_cols = cur_disp;
        } else if cur_disp >= self.left_cols + cols_visible {
            self.left_cols = cur_disp + 1 - cols_visible;
        }

        let painter = ui.painter_at(text_rect);
        let last = (self.top + visible + 1).min(self.lines());
        let start_byte = self.rope.line_to_byte(self.top);
        let end_byte = self.rope.line_to_byte(last);
        // Only the drawn part of each line: a minified file is one long line.
        let spans: Vec<_> = (self.top..last)
            .map(|l| {
                let a = self.rope.line_to_char(l);
                let b = a + self.line_len(l).min(MAX_LINE_CHARS);
                self.spans(self.rope.char_to_byte(a)..self.rope.char_to_byte(b))
            })
            .collect();
        let errors: Vec<Range<usize>> = self.syntax.as_ref().map(|s| s.errors.iter().filter(|r| r.end > start_byte && r.start < end_byte).cloned().collect()).unwrap_or_default();
        let sel = self.selection();

        for (row, l) in (self.top..last).enumerate() {
            let y = text_rect.min.y + row as f32 * row_h;
            painter.text(Pos2::new(text_rect.min.x, y), egui::Align2::LEFT_TOP, format!("{}", l + 1), font.clone(), Color32::from_gray(if l == cur_line { 200 } else { 110 }));
            let line_byte = self.rope.line_to_byte(l);
            let line_char = self.rope.line_to_char(l);
            let n = self.line_len(l);
            let drawn_end = self.rope.char_to_byte(line_char + n.min(MAX_LINE_CHARS));
            let shades = line_shades(line_byte..drawn_end, &spans[row], &errors);
            // Selection highlight.
            if let Some(s) = &sel {
                let (a, b) = (s.start.max(line_char), s.end.min(line_char + n + 1));
                if a < b || (s.start <= line_char + n && s.end > line_char + n) {
                    let da = self.col_to_display(l, a.saturating_sub(line_char)) as f32 - self.left_cols as f32;
                    let db = self.col_to_display(l, b.saturating_sub(line_char).min(n)) as f32 - self.left_cols as f32 + if s.end > line_char + n { 0.6 } else { 0.0 };
                    let r = Rect::from_min_max(Pos2::new(text_x + da.max(0.0) * glyph, y), Pos2::new(text_x + db.max(0.0) * glyph, y + row_h));
                    painter.rect_filled(r, 0.0, Color32::from_gray(60));
                }
            }
            // The line, shaded, tabs expanded, cut at MAX_LINE_CHARS.
            let mut job = LayoutJob::default();
            let mut disp = 0usize;
            let mut byte = line_byte;
            let mut run = String::new();
            let mut run_fmt: Option<(Shade, bool)> = None;
            let fmt = |sh: Shade, err: bool| TextFormat {
                font_id: font.clone(),
                color: Color32::from_gray(sh.grey),
                italics: sh.italic,
                underline: if err { Stroke::new(1.5, Color32::WHITE) } else { Stroke::NONE },
                ..Default::default()
            };
            for ch in self.rope.line(l).chars().take(n.min(MAX_LINE_CHARS)) {
                let w = if ch == '\t' { TAB - disp % TAB } else { 1 };
                let (sh, err) = shades[byte - line_byte];
                if disp + w > self.left_cols && disp < self.left_cols + cols_visible + 1 {
                    if run_fmt != Some((sh, err)) {
                        if let Some((s, e)) = run_fmt {
                            job.append(&std::mem::take(&mut run), 0.0, fmt(s, e));
                        }
                        run_fmt = Some((sh, err));
                    }
                    if ch == '\t' {
                        run.push_str(&" ".repeat(w));
                    } else {
                        run.push(ch);
                    }
                } else if disp < self.left_cols && disp + w > self.left_cols {
                    run.push_str(&" ".repeat(disp + w - self.left_cols));
                }
                disp += w;
                byte += ch.len_utf8();
            }
            if let Some((s, e)) = run_fmt {
                job.append(&run, 0.0, fmt(s, e));
            }
            if n > MAX_LINE_CHARS {
                job.append(" …", 0.0, fmt(Shade { grey: 120, italic: true }, false));
            }
            // An error at the end of a line (a missing `}`) still shows.
            let line_end_byte = line_byte + self.rope.line(l).len_bytes();
            if errors.iter().any(|r| r.start >= byte && r.start < line_end_byte.max(byte + 1)) {
                job.append(" ", 0.0, fmt(PLAIN, true));
            }
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(Pos2::new(text_x, y), galley, Color32::WHITE);
            // Cursor.
            if l == cur_line && (self.editing || focused) {
                let x = text_x + (cur_disp as f32 - self.left_cols as f32) * glyph;
                painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), Vec2::new(if self.editing { 2.0 } else { 1.0 }, row_h)), 0.0, Color32::WHITE);
            }
        }

        // Status line: position, language, errors, mode, message.
        let mut status = format!("Ln {}, Col {} · {} lines", cur_line + 1, self.col_of(self.cursor) + 1, self.lines());
        if let Some(l) = self.lang() {
            status.push_str(&format!(" · {l:?}").to_lowercase().replace("csharp", "c#"));
            match &self.syntax {
                Some(s) if s.pending.is_some() => status.push_str(" · reading syntax…"),
                Some(s) if !s.errors.is_empty() => status.push_str(&format!(" · {} syntax error{} (F8)", s.errors.len(), if s.errors.len() == 1 { "" } else { "s" })),
                _ => status.push_str(" · no syntax errors"),
            }
        }
        if let Some(p) = self.plain {
            status.push_str(&format!(" · {}", p.label()));
        }
        if let Some(enc) = self.encoding.label() {
            status.push_str(&format!(" · {enc}"));
        }
        if self.newline == "\r\n" {
            status.push_str(" · crlf");
        }
        status.push_str(match (self.editing, self.dirty) {
            (true, true) => " · editing, unsaved",
            (true, false) => " · editing",
            _ => " · read-only (Ctrl+Shift+E to edit)",
        });
        if let Some(m) = &self.message {
            status.push_str(&format!(" · {m}"));
        }
        let sy = body.max.y - status_h + 2.0;
        ui.painter().hline(body.x_range(), sy - 2.0, Stroke::new(1.0, Color32::from_gray(28)));
        ui.painter().text(Pos2::new(body.min.x, sy), egui::Align2::LEFT_TOP, status, FontId::monospace(12.0), Color32::from_gray(170));
    }

    fn col_to_display(&self, l: usize, col: usize) -> usize {
        let mut d = 0;
        for ch in self.rope.line(l).chars().take(col.min(MAX_LINE_CHARS)) {
            d += if ch == '\t' { TAB - d % TAB } else { 1 };
        }
        d
    }

    fn display_to_col(&self, l: usize, disp: usize) -> usize {
        let n = self.line_len(l);
        let mut d = 0;
        for (i, ch) in self.rope.line(l).chars().take(n).enumerate() {
            let w = if ch == '\t' { TAB - d % TAB } else { 1 };
            if d + w / 2 >= disp {
                return i;
            }
            d += w;
        }
        n
    }

    /// The find/replace and go-to rows. Returns the height they take.
    fn bars(&mut self, ui: &mut egui::Ui, body: Rect) -> f32 {
        let mut h = 0.0;
        let row = 28.0;
        if self.goto.is_some() {
            let r = Rect::from_min_size(body.min, Vec2::new(body.width(), row));
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, "go to line", FontId::proportional(13.0), Color32::from_gray(150));
            let field = Rect::from_min_size(Pos2::new(r.min.x + 80.0, r.min.y + 4.0), Vec2::new(90.0, 20.0));
            let goto = self.goto.as_mut().unwrap();
            let resp = ui.put(field, egui::TextEdit::singleline(goto).hint_text(format!("1–{}", self.rope.len_lines())));
            if std::mem::take(&mut self.goto_focus) {
                resp.request_focus();
            }
            if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Ok(n) = self.goto.as_ref().unwrap().trim().parse::<usize>() {
                        self.goto_line(n);
                    }
                }
                self.goto = None;
                ui.memory_mut(|m| m.request_focus(self.id));
            }
            h += row;
        }
        if self.find.is_some() {
            let r = Rect::from_min_size(body.min + Vec2::new(0.0, h), Vec2::new(body.width(), row));
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, "find", FontId::proportional(13.0), Color32::from_gray(150));
            let f = self.find.as_mut().unwrap();
            let field = Rect::from_min_size(Pos2::new(r.min.x + 40.0, r.min.y + 4.0), Vec2::new(220.0, 20.0));
            let resp = ui.put(field, egui::TextEdit::singleline(&mut f.query));
            if std::mem::take(&mut f.focus) {
                resp.request_focus();
            }
            let (q, enter) = (f.query.clone(), resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            let replacing = f.replacing && self.editing;
            let mut x = field.max.x + 12.0;
            let mut button = |ui: &mut egui::Ui, label: &str| {
                let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), Color32::WHITE);
                let br = Rect::from_min_size(Pos2::new(x, r.min.y), Vec2::new(galley.size().x + 8.0, row));
                let resp = ui.interact(br, ui.scope_id().with(("findbtn", label)), Sense::click());
                let c = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(160) };
                ui.painter().galley(Pos2::new(x + 4.0, r.center().y - galley.size().y / 2.0), galley, c);
                x = br.max.x + 4.0;
                resp.clicked()
            };
            let (next, prev) = (button(ui, "next"), button(ui, "previous"));
            let mut rep = (String::new(), false, false);
            if replacing {
                let rx = x + 12.0;
                ui.painter().text(Pos2::new(rx, r.center().y), egui::Align2::LEFT_CENTER, "with", FontId::proportional(13.0), Color32::from_gray(150));
                let field = Rect::from_min_size(Pos2::new(rx + 36.0, r.min.y + 4.0), Vec2::new(180.0, 20.0));
                let f = self.find.as_mut().unwrap();
                ui.put(field, egui::TextEdit::singleline(&mut f.replace));
                rep.0 = f.replace.clone();
                x = field.max.x + 12.0;
                let mut button = |ui: &mut egui::Ui, label: &str| {
                    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), Color32::WHITE);
                    let br = Rect::from_min_size(Pos2::new(x, r.min.y), Vec2::new(galley.size().x + 8.0, row));
                    let resp = ui.interact(br, ui.scope_id().with(("repbtn", label)), Sense::click());
                    let c = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(160) };
                    ui.painter().galley(Pos2::new(x + 4.0, r.center().y - galley.size().y / 2.0), galley, c);
                    x = br.max.x + 4.0;
                    resp.clicked()
                };
                rep.1 = button(ui, "replace");
                rep.2 = button(ui, "all");
            }
            if next || enter {
                self.find_next(&q, false);
            }
            if prev {
                self.find_next(&q, true);
            }
            if rep.1 {
                self.replace_one(&q, &rep.0);
            }
            if rep.2 {
                self.replace_all(&q, &rep.0);
            }
            h += row;
        }
        if h > 0.0 {
            ui.painter().hline(body.x_range(), body.min.y + h - 0.5, Stroke::new(1.0, Color32::from_gray(28)));
        }
        h
    }
}

/// Each byte of a line: its shade, later spans over earlier ones, and whether
/// it is in an error. Filled once per span: searching every span for every
/// character froze the window on screens of long minified lines.
fn line_shades(line: Range<usize>, spans: &[(usize, usize, Shade)], errors: &[Range<usize>]) -> Vec<(Shade, bool)> {
    let mut out = vec![(PLAIN, false); line.len()];
    let clip = |a: usize, b: usize| {
        let a = a.clamp(line.start, line.end);
        a - line.start..b.clamp(a, line.end) - line.start
    };
    for &(a, b, sh) in spans {
        out[clip(a, b)].iter_mut().for_each(|c| c.0 = sh);
    }
    for r in errors {
        out[clip(r.start, r.end)].iter_mut().for_each(|c| c.1 = true);
    }
    out
}

/// The temp file's name. A dotfile keeps its own name in front, so a
/// leftover `.env.pry-1.tmp` still matches a `.env*` ignore rule.
type Stamp = (u64, std::time::SystemTime);

fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn temp_name(name: &str) -> String {
    let dot = if name.starts_with('.') { "" } else { "." };
    format!("{dot}{name}.pry-{}.tmp", std::process::id())
}

/// ReplaceFileW: swaps `tmp` in for `target`, keeping target's ACL,
/// attributes and creation time.
fn replace_file(target: &Path, tmp: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    let w = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (t, s) = (w(target), w(tmp));
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::ReplaceFileW(t.as_ptr(), s.as_ptr(), std::ptr::null(), windows_sys::Win32::Storage::FileSystem::REPLACEFILE_IGNORE_MERGE_ERRORS, std::ptr::null(), std::ptr::null())
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(format!("couldn't replace the file: {}", std::io::Error::last_os_error()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(text: &str, lang: Option<Lang>) -> Editor {
        let mut e = Editor::from_bytes(Path::new(r"C:\x\t.rs"), text.as_bytes(), lang);
        e.editing = true;
        e
    }

    #[test]
    fn double_click_past_the_end_selects_nothing_and_does_not_panic() {
        for text in ["", "one two"] {
            let e = ed(text, None);
            let len = e.rope.len_chars();
            assert_eq!(e.word_bound(len + 1, -1), e.word_bound(len, -1));
            assert_eq!(e.word_bound(len + 1, 1), len);
        }
    }

    #[test]
    fn a_blank_first_line_does_not_shade_the_whole_file() {
        let mut e = ed("\nx = 1\ny = \"two\"\n", Some(Lang::Python));
        wait_parse(&mut e);
        // The first line's own range is 0..0, which tree-sitter reads as "to the end".
        assert!(e.spans(0..0).is_empty());
        assert!(!e.spans(1..e.rope.len_bytes()).is_empty());
    }

    /// Enter in find or go-to is for that field: it used to reach the text too
    /// and replace the match just found with a line break.
    #[test]
    fn enter_in_a_bar_does_not_edit_the_text() {
        for goto in [false, true] {
            let ctx = egui::Context::default();
            let mut e = ed("ab\ncd\n", None);
            if goto {
                (e.goto, e.goto_focus) = (Some("2".into()), true);
            } else {
                e.find = Some(Find { query: "cd".into(), replace: String::new(), replacing: false, focus: true });
            }
            let enter = egui::Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            for events in [vec![], vec![], vec![enter]] {
                let input = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    let r = ui.max_rect();
                    e.ui(ui, r, 1.0);
                });
                out.textures_delta.clear();
            }
            assert_eq!(e.line_of(e.cursor), 1, "the Enter did reach the bar");
            assert_eq!(e.text(), "ab\ncd\n");
        }
    }

    #[test]
    fn line_shades_clip_and_let_later_spans_win() {
        let (a, b) = (shade_for("string"), shade_for("keyword"));
        let got = line_shades(10..14, &[(0, 99, a), (11, 12, b), (20, 30, b)], &[13..40]);
        assert_eq!(got, vec![(a, false), (b, false), (a, false), (a, true)]);
    }

    #[test]
    fn typing_during_the_first_parse_keeps_its_tree() {
        let mut e = ed("fn main() {}\n", Some(Lang::Rust));
        e.replace(0..0, "// hi\n", false);
        assert_eq!(e.syntax.as_ref().unwrap().queued.len(), 1);
        wait_parse(&mut e);
        let s = e.syntax.as_ref().unwrap();
        let mut fresh = ed(&e.text(), Some(Lang::Rust));
        wait_parse(&mut fresh);
        let sexp = |s: &Syntax| s.tree.as_ref().unwrap().root_node().to_sexp();
        assert_eq!(sexp(s), sexp(fresh.syntax.as_ref().unwrap()));
    }

    #[test]
    fn another_programs_change_is_noticed() {
        let dir = std::env::temp_dir().join(format!("pry-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".env");
        std::fs::write(&path, "A=1\n").unwrap();
        let mut e = Editor::open(&path).unwrap();
        assert!(!e.changed_on_disk());
        e.insert_for_test("B=2\n");
        e.save().unwrap();
        assert!(!e.changed_on_disk());
        std::fs::write(&path, "changed elsewhere\n").unwrap();
        assert!(e.changed_on_disk());
        std::fs::remove_file(&path).unwrap();
        assert!(e.changed_on_disk());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn wait_parse(e: &mut Editor) {
        for _ in 0..500 {
            e.reparse();
            if e.syntax.as_ref().is_none_or(|s| s.pending.is_none()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn typing_groups_into_one_undo() {
        let mut e = ed("ab", None);
        e.cursor = 1;
        for c in ["x", "y", "z"] {
            let r = e.cursor..e.cursor;
            e.replace(r, c, true);
        }
        assert_eq!(e.text(), "axyzb");
        e.undo();
        assert_eq!(e.text(), "ab", "one undo removes the whole run of typing");
        e.redo();
        assert_eq!(e.text(), "axyzb");
        assert!(e.dirty);
    }

    #[test]
    fn crlf_is_kept_and_deleted_as_one() {
        let mut e = ed("a\r\nb\r\n", None);
        assert_eq!(e.newline, "\r\n");
        e.cursor = 3;
        e.key(Key::Backspace, Modifiers::NONE, 20, true);
        assert_eq!(e.text(), "ab\r\n");
        e.key(Key::Enter, Modifiers::NONE, 20, true);
        assert_eq!(e.text(), "a\r\nb\r\n");
    }

    #[test]
    fn enter_keeps_indent_and_tab_indents() {
        let mut e = ed("    let x;", None);
        e.cursor = e.rope.len_chars();
        e.key(Key::Enter, Modifiers::NONE, 20, true);
        assert_eq!(e.text(), "    let x;\n    ");
        e.key(Key::Tab, Modifiers::NONE, 20, true);
        assert_eq!(e.text(), "    let x;\n        ");
    }

    #[test]
    fn read_only_refuses_edits_but_copies() {
        let mut e = ed("hello", None);
        e.editing = false;
        e.cursor = 5;
        e.key(Key::Backspace, Modifiers::NONE, 20, false);
        assert_eq!(e.text(), "hello");
        let mut bad = Editor::from_bytes(Path::new("x.bin"), b"\x01\x00\x02\xff", None);
        bad.toggle_editing();
        assert!(!bad.editing && !bad.editable);
    }

    #[test]
    fn find_replace_and_goto() {
        let mut e = ed("one two one\nthree one", None);
        assert!(e.find_next("one", false));
        assert_eq!(e.selection(), Some(0..3));
        assert!(e.find_next("one", false));
        assert_eq!(e.selection(), Some(8..11));
        e.replace_one("one", "1");
        assert_eq!(e.text(), "one two 1\nthree one");
        assert_eq!(e.replace_all("one", "1"), 2);
        assert_eq!(e.text(), "1 two 1\nthree 1");
        e.undo();
        assert_eq!(e.text(), "one two 1\nthree one", "replace all undoes in one step");
        e.goto_line(2);
        assert_eq!(e.line_of(e.cursor), 1);
        assert!(!e.find_next("missing", false));
    }

    #[test]
    fn syntax_errors_and_shading() {
        let mut e = ed("fn main() { let x = 1; }\n", Some(Lang::Rust));
        wait_parse(&mut e);
        assert_eq!(e.error_count(), 0);
        let spans = e.spans(0..e.rope.len_bytes());
        assert!(spans.iter().any(|(a, b, s)| &e.text()[*a..*b] == "fn" && s.grey == 255), "fn is a keyword");
        // Break it: drop the closing brace; incremental reparse finds it.
        let end = e.rope.len_chars();
        e.replace(end - 2..end - 1, "", false);
        e.reparse();
        assert!(e.error_count() >= 1, "missing brace is a syntax error");
        e.undo();
        e.reparse();
        assert_eq!(e.error_count(), 0);
    }

    #[test]
    fn every_language_has_a_working_query() {
        for l in [Lang::Rust, Lang::Python, Lang::JavaScript, Lang::TypeScript, Lang::Tsx, Lang::Json, Lang::C, Lang::Cpp, Lang::Go, Lang::Java, Lang::CSharp, Lang::Html, Lang::Css, Lang::Bash, Lang::Toml, Lang::Yaml, Lang::Ruby, Lang::Lua] {
            assert!(Query::new(&l.language(), &l.query()).is_ok(), "{l:?} query doesn't compile");
        }
    }

    #[test]
    fn dotfiles_are_recognised_by_name() {
        let k = |n: &str| kind_of(Path::new(n));
        assert_eq!(k(".env"), (None, Some(Plain::Env)));
        assert_eq!(k(".env.local"), (None, Some(Plain::Env)));
        assert_eq!(k("prod.env"), (None, Some(Plain::Env)));
        assert_eq!(k(".zshrc"), (Some(Lang::Bash), None));
        assert_eq!(k(".gitignore"), (None, Some(Plain::Conf)));
        assert_eq!(k("main.rs"), (Some(Lang::Rust), None));
        assert!(temp_name(".env").starts_with(".env.pry-"));
    }

    #[test]
    fn env_lines_shade_keys_and_comments() {
        let spans = Plain::Env.spans("API_KEY=abc\n");
        assert_eq!(spans[0], (0, 7, shade_for("type")));
        assert_eq!(spans[2], (8, 11, shade_for("string")));
        assert_eq!(Plain::Env.spans("  # note\r\n"), vec![(2, 8, shade_for("comment"))]);
    }

    #[test]
    fn saving_keeps_utf16_and_env_files() {
        let d = std::env::temp_dir().join(format!("pry-enc-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (name, before, after) in [
            (".env", &b"A=1\r\n"[..], &b"A=1\r\nB"[..]),
            ("u16.txt", &b"\xFF\xFEh\0"[..], &b"\xFF\xFEh\0B\0"[..]),
            ("old.txt", &b"caf\xE9 "[..], &b"caf\xE9 B"[..]),
        ] {
            let p = d.join(name);
            std::fs::write(&p, before).unwrap();
            let mut e = Editor::open(&p).unwrap();
            assert!(e.editable, "{name}");
            let end = e.rope.len_chars();
            e.replace(end..end, "B", false);
            e.save().unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), after, "{name}");
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no temp files left");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn atomic_save_keeps_bom_and_newlines() {
        let d = std::env::temp_dir().join(format!("pry-editor-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.txt");
        std::fs::write(&p, b"\xEF\xBB\xBFone\r\ntwo\r\n").unwrap();
        let mut e = Editor::open(&p).unwrap();
        e.editing = true;
        e.cursor = e.rope.len_chars();
        e.replace(e.cursor..e.cursor, "three", true);
        e.save().unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"\xEF\xBB\xBFone\r\ntwo\r\nthree");
        assert!(!e.dirty);
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().ends_with(".tmp")), "temp file left behind");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn find_scrolls_to_a_match_below_a_short_window() {
        let text = format!("{}needle\n", "x\n".repeat(15));
        let mut e = Editor::from_bytes(Path::new("a.txt"), text.as_bytes(), None);
        e.rows = 8;
        assert!(e.find_next("needle", false));
        assert!(e.top <= 15 && 15 < e.top + e.rows, "top {}", e.top);
    }
}
