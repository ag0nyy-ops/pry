// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Documents (v0.5): pdf, office files, rtf and epub. Spec: docs/documents.md.
//!
//! The rule is the same as for web pages: documents are shown, never run.
//! - PDF goes through Windows' own renderer (Windows.Data.Pdf), which draws
//!   each page to an image. No PDF JavaScript, forms or links can run.
//! - docx, odt, pptx, odp, rtf, doc, ppt and spreadsheets are turned into
//!   plain HTML by pry and shown in the HTML viewer (scripts off, no
//!   network); their pictures are served from inside the file.
//! - epub chapters are served straight out of the zip, with a contents page.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// What kind of document a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doc {
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Odt,
    Ods,
    Odp,
    Epub,
    Rtf,
    Doc,
    Xls,
    Ppt,
}

impl Doc {
    /// From detection (`found` is detect.rs's name) and the extension.
    /// Office files are zips or OLE files underneath, so the extension
    /// decides which reader to use, and a zip is checked for its parts.
    pub fn from(found: &str, ext: &str, head: &[u8], path: &Path) -> Option<Doc> {
        let ext = ext.to_ascii_lowercase();
        match found {
            "pdf" => return Some(Doc::Pdf),
            "ole document" => {
                return match ext.as_str() {
                    "doc" | "dot" => Some(Doc::Doc),
                    "xls" | "xlt" => Some(Doc::Xls),
                    "ppt" | "pps" | "pot" => Some(Doc::Ppt),
                    _ => None,
                }
            }
            "zip" => {
                let want = match ext.as_str() {
                    "docx" | "docm" | "dotx" => (Doc::Docx, "word/document.xml"),
                    "xlsx" | "xlsm" => (Doc::Xlsx, "xl/workbook.xml"),
                    "pptx" | "pptm" | "ppsx" => (Doc::Pptx, "ppt/presentation.xml"),
                    "odt" => (Doc::Odt, "content.xml"),
                    "ods" => (Doc::Ods, "content.xml"),
                    "odp" => (Doc::Odp, "content.xml"),
                    "epub" => (Doc::Epub, "META-INF/container.xml"),
                    _ => return None,
                };
                let z = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
                return z.index_for_name(want.1).map(|_| want.0);
            }
            _ => {}
        }
        if head.starts_with(b"{\\rtf") {
            return Some(Doc::Rtf);
        }
        None
    }

    pub fn label(self) -> &'static str {
        match self {
            Doc::Pdf => "pdf",
            Doc::Docx => "docx",
            Doc::Xlsx => "xlsx",
            Doc::Pptx => "pptx",
            Doc::Odt => "odt",
            Doc::Ods => "ods",
            Doc::Odp => "odp",
            Doc::Epub => "epub",
            Doc::Rtf => "rtf",
            Doc::Doc => "doc",
            Doc::Xls => "xls",
            Doc::Ppt => "ppt",
        }
    }
}

// ---------------------------------------------------------------------------
// HTML output

/// A document turned into HTML. Paths in it that aren't `/` are served from
/// inside `zip` (pictures, epub chapters and their styles).
pub struct Generated {
    pub html: String,
    pub zip: Option<PathBuf>,
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// The page around converted content: readable, quiet, print-like.
fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><title>{}</title><style>\
         body{{font:15px/1.55 'Segoe UI',system-ui,sans-serif;max-width:52rem;margin:2rem auto;padding:0 1.5rem;color:#111;background:#fff}}\
         h1,h2,h3{{line-height:1.25}} img{{max-width:100%;height:auto}}\
         table{{border-collapse:collapse;margin:1rem 0}} td,th{{border:1px solid #ccc;padding:.2rem .5rem;vertical-align:top}}\
         section.slide{{border:1px solid #ccc;padding:1rem 1.5rem;margin:1.5rem 0}} .note{{color:#666;font-size:13px}}\
         pre{{white-space:pre-wrap}}</style>{}",
        esc(title),
        body
    )
}

pub fn generate(doc: Doc, path: &Path) -> Result<Generated, String> {
    let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let in_zip = |html: String| Ok(Generated { html: page(&title, &html), zip: Some(path.to_path_buf()) });
    match doc {
        Doc::Docx => in_zip(docx(path)?),
        Doc::Pptx => in_zip(pptx(path)?),
        Doc::Odt | Doc::Odp => in_zip(odf(path, doc == Doc::Odp)?),
        Doc::Xlsx | Doc::Xls | Doc::Ods => Ok(Generated { html: page(&title, &sheets(path)?), zip: None }),
        Doc::Epub => epub(path, &title),
        Doc::Rtf => {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            Ok(Generated { html: page(&title, &rtf_to_html(&bytes)), zip: None })
        }
        Doc::Doc => Ok(Generated { html: page(&title, &paragraphs(&word97_text(path)?)), zip: None }),
        Doc::Ppt => Ok(Generated { html: page(&title, &ppt97_html(path)?), zip: None }),
        Doc::Pdf => Err("pdf isn't converted to html".into()),
    }
}

fn paragraphs(text: &str) -> String {
    text.split('\n').filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", esc(p).replace('\t', " &emsp; "))).collect()
}

fn read_entry(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let f = z.by_name(name).ok()?;
    String::from_utf8(crate::safepath::read_capped(f).ok()?).ok()
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// `Id -> Target` from an OOXML .rels part, resolved against `base`.
fn rels(xml: &str, base: &str) -> HashMap<String, String> {
    use quick_xml::events::Event;
    let mut out = HashMap::new();
    let mut r = quick_xml::Reader::from_str(xml);
    loop {
        match r.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.local_name().as_ref() == "Relationship" => {
                let (mut id, mut target) = (String::new(), String::new());
                for a in e.attributes().flatten() {
                    let v = aval(&a);
                    match a.key.local_name().as_ref() {
                        "Id" => id = v,
                        "Target" => target = v,
                        _ => {}
                    }
                }
                out.insert(id, resolve(base, &target));
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// "word/" + "media/a.png" -> "word/media/a.png"; handles "../" and "/".
fn resolve(base: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn attr(e: &quick_xml::events::BytesStart, local: &str) -> Option<String> {
    e.attributes().flatten().find(|a| a.key.local_name().as_ref() == local).map(|a| aval(&a))
}

/// An attribute's value with entities replaced.
fn aval(a: &quick_xml::events::attributes::Attribute) -> String {
    quick_xml::escape::unescape(&a.value).map(|v| v.into_owned()).unwrap_or_else(|_| a.value.to_string())
}

/// A zip path as a URL path, each segment percent-encoded.
fn res_url(entry: &str) -> String {
    let segs: Vec<String> = entry.split('/').map(crate::html::percent_encode_segment).collect();
    format!("/{}", segs.join("/"))
}

fn docx(path: &Path) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut z = open_zip(path)?;
    let xml = read_entry(&mut z, "word/document.xml").ok_or("no word/document.xml")?;
    let rel = read_entry(&mut z, "word/_rels/document.xml.rels").map(|x| rels(&x, "word")).unwrap_or_default();
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut out = String::new();
    let mut para = String::new();
    let (mut tag, mut bold, mut italic, mut under, mut in_text, mut list) = ("p", false, false, false, false, false);
    // A text box holds paragraphs inside a paragraph.
    let mut outer: Vec<(String, &str, bool)> = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "p" => {
                outer.push((std::mem::take(&mut para), tag, list));
                (tag, list) = ("p", false);
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "pStyle" => {
                    let v = attr(&e, "val").unwrap_or_default().to_ascii_lowercase();
                    tag = match v.as_str() {
                        "title" | "heading1" => "h1",
                        "heading2" | "subtitle" => "h2",
                        "heading3" => "h3",
                        "heading4" | "heading5" | "heading6" => "h4",
                        _ => tag,
                    };
                }
                "numPr" => list = true,
                "r" => (bold, italic, under) = (false, false, false),
                "b" => bold = attr(&e, "val").is_none_or(|v| v != "0" && v != "false"),
                "i" => italic = attr(&e, "val").is_none_or(|v| v != "0" && v != "false"),
                "u" => under = attr(&e, "val").is_none_or(|v| v != "none"),
                "t" => in_text = true,
                "tab" => para.push_str(" &emsp; "),
                "br" | "cr" => para.push_str("<br>"),
                "tbl" => out.push_str("<table>"),
                "tr" => out.push_str("<tr>"),
                "tc" => out.push_str("<td>"),
                "blip" => {
                    if let Some(target) = attr(&e, "embed").and_then(|id| rel.get(&id).cloned()) {
                        para.push_str(&format!("<img src=\"{}\" alt=\"\">", res_url(&target)));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => {
                let s = esc(&t.as_ref().to_string());
                let mut s = s;
                if bold {
                    s = format!("<b>{s}</b>");
                }
                if italic {
                    s = format!("<i>{s}</i>");
                }
                if under {
                    s = format!("<u>{s}</u>");
                }
                para.push_str(&s);
            }
            Ok(Event::GeneralRef(g)) if in_text => {
                para.push_str(&format!("&{};", g.as_ref()));
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => {
                    if list && tag == "p" {
                        out.push_str(&format!("<p>• {para}</p>"));
                    } else {
                        out.push_str(&format!("<{tag}>{para}</{tag}>"));
                    }
                    (para, tag, list) = outer.pop().unwrap_or((String::new(), "p", false));
                }
                "tc" => out.push_str("</td>"),
                "tr" => out.push_str("</tr>"),
                "tbl" => out.push_str("</table>"),
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("document.xml: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

fn slide_number(name: &str) -> Option<u32> {
    name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()
}

fn pptx(path: &Path) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut z = open_zip(path)?;
    let mut slides: Vec<(u32, String)> = z.file_names().filter_map(|n| {
        let n = n.ok()?;
        slide_number(&n).map(|k| (k, n.to_string()))
    }).collect();
    slides.sort();
    let mut out = String::new();
    for (k, name) in slides {
        let xml = read_entry(&mut z, &name).unwrap_or_default();
        let rel = read_entry(&mut z, &format!("ppt/slides/_rels/slide{k}.xml.rels")).map(|x| rels(&x, "ppt/slides")).unwrap_or_default();
        let mut r = quick_xml::Reader::from_str(&xml);
        let (mut body, mut para, mut in_text) = (String::new(), String::new(), false);
        loop {
            match r.read_event() {
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                    "t" => in_text = true,
                    "br" => para.push_str("<br>"),
                    "blip" => {
                        if let Some(target) = attr(&e, "embed").and_then(|id| rel.get(&id).cloned()) {
                            body.push_str(&format!("<img src=\"{}\" alt=\"\">", res_url(&target)));
                        }
                    }
                    _ => {}
                },
                Ok(Event::Text(t)) if in_text => para.push_str(&esc(&t.as_ref().to_string())),
                Ok(Event::GeneralRef(g)) if in_text => para.push_str(&format!("&{};", g.as_ref())),
                Ok(Event::End(e)) => match e.local_name().as_ref() {
                    "t" => in_text = false,
                    "p" => {
                        if !para.trim().is_empty() {
                            body.push_str(&format!("<p>{para}</p>"));
                        }
                        para.clear();
                    }
                    _ => {}
                },
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        out.push_str(&format!("<section class=slide><p class=note>Slide {k}</p>{body}</section>"));
    }
    if out.is_empty() {
        return Err("no slides found".into());
    }
    Ok(out)
}

fn odf_image(e: &quick_xml::events::BytesStart, out: &mut String) {
    if let Some(h) = attr(e, "href") {
        if !h.contains(':') {
            out.push_str(&format!("<img src=\"{}\" alt=\"\">", res_url(h.trim_start_matches("./"))));
        }
    }
}

/// OpenDocument text or presentation (content.xml).
fn odf(path: &Path, slides: bool) -> Result<String, String> {
    use quick_xml::events::Event;
    let mut z = open_zip(path)?;
    let xml = read_entry(&mut z, "content.xml").ok_or("no content.xml")?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut out = String::new();
    let mut stack: Vec<String> = Vec::new();
    let mut slide = 0;
    let mut text_depth = 0;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "draw:image" {
                    odf_image(&e, &mut out);
                }
                let open = match name.as_str() {
                    "text:h" => {
                        let lvl = attr(&e, "outline-level").and_then(|l| l.parse::<u8>().ok()).unwrap_or(1).clamp(1, 4);
                        format!("h{lvl}")
                    }
                    "text:p" => "p".into(),
                    "text:list" => "ul".into(),
                    "text:list-item" => "li".into(),
                    "table:table" => "table".into(),
                    "table:table-row" => "tr".into(),
                    "table:table-cell" => "td".into(),
                    "draw:page" if slides => {
                        slide += 1;
                        out.push_str(&format!("<section class=slide><p class=note>Slide {slide}</p>"));
                        stack.push("/section".into());
                        continue;
                    }
                    _ => {
                        stack.push(String::new());
                        continue;
                    }
                };
                if open.starts_with('h') || open == "p" {
                    text_depth += 1;
                }
                out.push_str(&format!("<{open}>"));
                stack.push(format!("/{open}"));
            }
            Ok(Event::Empty(e)) => match e.name().as_ref() {
                "text:line-break" => out.push_str("<br>"),
                "text:tab" => out.push_str(" &emsp; "),
                "text:s" => {
                    let n = attr(&e, "c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1).min(64);
                    out.push_str(&" ".repeat(n));
                }
                "draw:image" => odf_image(&e, &mut out),
                _ => {}
            },
            Ok(Event::Text(t)) if text_depth > 0 => out.push_str(&esc(&t.as_ref().to_string())),
            Ok(Event::GeneralRef(g)) if text_depth > 0 => out.push_str(&format!("&{};", g.as_ref())),
            Ok(Event::End(_)) => {
                if let Some(close) = stack.pop() {
                    if !close.is_empty() {
                        if close == "/p" || close.starts_with("/h") {
                            text_depth -= 1;
                        }
                        out.push_str(&format!("<{close}>"));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("content.xml: {e}")),
            _ => {}
        }
    }
    Ok(out)
}

const MAX_ROWS: usize = 5000;
const MAX_COLS: usize = 200;

/// xlsx, xls and ods through calamine: each sheet as a table.
fn sheets(path: &Path) -> Result<String, String> {
    use calamine::{Reader, Sheets};
    let mut wb = calamine::open_workbook_auto(path).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for name in wb.sheet_names() {
        let sheet = match &mut wb {
            Sheets::Xlsx(x) => xlsx_grid(x, &name),
            other => other.worksheet_range(&name).ok().map(|range| {
                let (rows, cols) = range.get_size();
                let grid = range.rows().take(MAX_ROWS).map(|r| r.iter().take(MAX_COLS).map(cell_text).collect()).collect();
                (grid, rows, cols)
            }),
        };
        let Some((grid, rows, cols)): Option<(Vec<Vec<String>>, usize, usize)> = sheet else { continue };
        out.push_str(&format!("<h2>{}</h2>", esc(&name)));
        if rows == 0 {
            out.push_str("<p class=note>empty</p>");
            continue;
        }
        out.push_str("<table>");
        for row in grid {
            out.push_str("<tr>");
            for cell in row {
                out.push_str(&format!("<td>{}</td>", esc(&cell)));
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
        if rows > MAX_ROWS || cols > MAX_COLS {
            out.push_str(&format!("<p class=note>{rows} rows × {cols} columns; showing the first {} × {}.</p>", rows.min(MAX_ROWS), cols.min(MAX_COLS)));
        }
    }
    Ok(out)
}

/// One xlsx sheet, cell by cell: two far-apart cells would otherwise make
/// calamine allocate everything between them.
fn xlsx_grid<R: Read + std::io::Seek>(x: &mut calamine::Xlsx<R>, name: &str) -> Option<(Vec<Vec<String>>, usize, usize)> {
    use calamine::{Data, DataRef};
    let mut reader = x.worksheet_cells_reader(name).ok()?;
    let mut cells: Vec<(u32, u32, String)> = Vec::new();
    let (mut top, mut left, mut bottom, mut right) = (u32::MAX, u32::MAX, 0, 0);
    while let Ok(Some(cell)) = reader.next_cell() {
        if matches!(cell.get_value(), DataRef::Empty) {
            continue;
        }
        let (row, col) = cell.get_position();
        (top, left, bottom, right) = (top.min(row), left.min(col), bottom.max(row), right.max(col));
        if ((row - top) as usize) < MAX_ROWS && cells.len() < MAX_ROWS * MAX_COLS {
            cells.push((row, col, cell_text(&Data::from(cell.get_value().clone()))));
        }
    }
    if top == u32::MAX {
        return Some((Vec::new(), 0, 0));
    }
    let (rows, cols) = ((bottom - top) as usize + 1, (right - left) as usize + 1);
    let mut grid = vec![vec![String::new(); cols.min(MAX_COLS)]; rows.min(MAX_ROWS)];
    for (row, col, text) in cells {
        if let Some(slot) = grid.get_mut((row - top) as usize).and_then(|r| r.get_mut((col - left) as usize)) {
            *slot = text;
        }
    }
    Some((grid, rows, cols))
}

/// A cell the way a spreadsheet shows it: dates and times, not serial numbers.
fn cell_text(cell: &calamine::Data) -> String {
    let calamine::Data::DateTime(t) = cell else { return cell.to_string() };
    if t.is_duration() {
        let s = (t.as_f64() * 86400.0).round() as i64;
        let sign = if s < 0 { "-" } else { "" };
        return format!("{sign}{}:{:02}:{:02}", s.abs() / 3600, s.abs() / 60 % 60, s.abs() % 60);
    }
    let (y, mo, d, h, mi, s, _) = t.to_ymd_hms_milli();
    let time = if s == 0 { format!("{h:02}:{mi:02}") } else { format!("{h:02}:{mi:02}:{s:02}") };
    if t.as_f64() < 1.0 {
        time
    } else if (h, mi, s) == (0, 0, 0) {
        format!("{y}-{mo:02}-{d:02}")
    } else {
        format!("{y}-{mo:02}-{d:02} {time}")
    }
}

/// epub: a contents page listing the spine; chapters come from the zip.
fn epub(path: &Path, title: &str) -> Result<Generated, String> {
    use quick_xml::events::Event;
    let mut z = open_zip(path)?;
    let container = read_entry(&mut z, "META-INF/container.xml").ok_or("no container.xml")?;
    let mut r = quick_xml::Reader::from_str(&container);
    let mut opf = None;
    loop {
        match r.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if e.local_name().as_ref() == "rootfile" => opf = attr(&e, "full-path"),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let opf = opf.ok_or("no rootfile in container.xml")?;
    let base = opf.rsplit_once('/').map(|(b, _)| b.to_string()).unwrap_or_default();
    let xml = read_entry(&mut z, &opf).ok_or("missing package document")?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let (mut items, mut spine, mut book) = (HashMap::new(), Vec::new(), String::new());
    let mut in_title = false;
    loop {
        match r.read_event() {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => match e.local_name().as_ref() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(&e, "id"), attr(&e, "href")) {
                        items.insert(id, resolve(&base, &crate::html::percent_decode(&href)));
                    }
                }
                "itemref" => spine.extend(attr(&e, "idref")),
                "title" => in_title = book.is_empty(),
                _ => {}
            },
            Ok(Event::Text(t)) if in_title => book.push_str(&t.as_ref().to_string()),
            Ok(Event::End(e)) if e.local_name().as_ref() == "title" => in_title = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let chapters: Vec<&String> = spine.iter().filter_map(|id| items.get(id)).collect();
    if chapters.is_empty() {
        return Err("the book has no chapters".into());
    }
    let mut body = format!("<h1>{}</h1><ol>", esc(if book.is_empty() { title } else { &book }));
    for (i, c) in chapters.iter().enumerate() {
        body.push_str(&format!("<li><a href=\"{}\">Chapter {}</a> <span class=note>{}</span></li>", res_url(c), i + 1, esc(c)));
    }
    body.push_str("</ol><p class=note>Chapters open here; Ctrl+Left/Right still walks the folder. Links inside the book work, links out of it don't.</p>");
    Ok(Generated { html: page(title, &body), zip: Some(path.to_path_buf()) })
}

// ---------------------------------------------------------------------------
// RTF

/// A small RTF reader: text, paragraphs, bold and italic, \'hh and \uN
/// characters. Font tables, pictures, fields' instructions and other
/// destinations are skipped.
pub fn rtf_to_html(b: &[u8]) -> String {
    let mut out = String::from("<p>");
    // Per group: (skip, bold, italic, uc skip count)
    let mut stack: Vec<(bool, bool, bool, usize)> = vec![(false, false, false, 1)];
    let mut i = 0;
    let mut pending_skip = 0usize;
    let (mut open_b, mut open_i) = (false, false);
    let text = |s: &str, st: &(bool, bool, bool, usize), out: &mut String, open_b: &mut bool, open_i: &mut bool| {
        if st.0 || s.is_empty() {
            return;
        }
        if st.1 != *open_b {
            out.push_str(if st.1 { "<b>" } else { "</b>" });
            *open_b = st.1;
        }
        if st.2 != *open_i {
            out.push_str(if st.2 { "<i>" } else { "</i>" });
            *open_i = st.2;
        }
        out.push_str(&esc(s));
    };
    const SKIP: &[&str] = &["fonttbl", "colortbl", "stylesheet", "info", "pict", "fldinst", "listtable", "listoverridetable", "themedata", "datastore", "latentstyles", "xmlnstbl", "rsidtbl", "generator", "header", "footer", "object", "bkmkstart", "bkmkend"];
    while i < b.len() {
        let c = b[i];
        match c {
            b'{' => {
                let top = *stack.last().unwrap();
                stack.push(top);
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&n) = b.get(i) else { break };
                if n == b'\\' || n == b'{' || n == b'}' {
                    let st = *stack.last().unwrap();
                    if pending_skip > 0 {
                        pending_skip -= 1;
                    } else {
                        text(&(n as char).to_string(), &st, &mut out, &mut open_b, &mut open_i);
                    }
                    i += 1;
                } else if n == b'*' {
                    stack.last_mut().unwrap().0 = true;
                    i += 1;
                } else if n == b'\'' {
                    let h = std::str::from_utf8(b.get(i + 1..i + 3).unwrap_or(b"")).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                    i += 3;
                    if pending_skip > 0 {
                        pending_skip -= 1;
                    } else if let Some(byte) = h {
                        let st = *stack.last().unwrap();
                        text(&cp1252(byte).to_string(), &st, &mut out, &mut open_b, &mut open_i);
                    }
                } else if n.is_ascii_alphabetic() {
                    let start = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&b[start..i]).unwrap_or("");
                    let num_start = i;
                    if i < b.len() && (b[i] == b'-' || b[i].is_ascii_digit()) {
                        i += 1;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let num: Option<i32> = std::str::from_utf8(&b[num_start..i]).ok().and_then(|s| s.parse().ok());
                    if i < b.len() && b[i] == b' ' {
                        i += 1;
                    }
                    let st = stack.last_mut().unwrap();
                    match word {
                        w if SKIP.contains(&w) => st.0 = true,
                        "par" | "line" | "sect" | "page" => {
                            if !st.0 {
                                if open_b {
                                    out.push_str("</b>");
                                    open_b = false;
                                }
                                if open_i {
                                    out.push_str("</i>");
                                    open_i = false;
                                }
                                out.push_str(if word == "line" { "<br>" } else { "</p><p>" });
                            }
                        }
                        "tab" => {
                            let st = *st;
                            text("\t", &st, &mut out, &mut open_b, &mut open_i);
                        }
                        "cell" => {
                            let st = *st;
                            text(" | ", &st, &mut out, &mut open_b, &mut open_i);
                        }
                        "b" => st.1 = num != Some(0),
                        "i" => st.2 = num != Some(0),
                        "plain" => (st.1, st.2) = (false, false),
                        "uc" => st.3 = num.unwrap_or(1).max(0) as usize,
                        "u" => {
                            let mut v = num.unwrap_or(0);
                            if v < 0 {
                                v += 65536;
                            }
                            let st = *st;
                            if let Some(ch) = char::from_u32(v as u32) {
                                text(&ch.to_string(), &st, &mut out, &mut open_b, &mut open_i);
                            }
                            pending_skip = st.3;
                        }
                        "emdash" => {
                            let st = *st;
                            text("—", &st, &mut out, &mut open_b, &mut open_i)
                        }
                        "endash" => {
                            let st = *st;
                            text("–", &st, &mut out, &mut open_b, &mut open_i)
                        }
                        "bullet" => {
                            let st = *st;
                            text("•", &st, &mut out, &mut open_b, &mut open_i)
                        }
                        "lquote" | "rquote" => {
                            let st = *st;
                            text(if word == "lquote" { "‘" } else { "’" }, &st, &mut out, &mut open_b, &mut open_i)
                        }
                        "ldblquote" | "rdblquote" => {
                            let st = *st;
                            text(if word == "ldblquote" { "“" } else { "”" }, &st, &mut out, &mut open_b, &mut open_i)
                        }
                        _ => {}
                    }
                } else {
                    // \~ \- \_ and other symbols.
                    let st = *stack.last().unwrap();
                    if n == b'~' {
                        text("\u{a0}", &st, &mut out, &mut open_b, &mut open_i);
                    }
                    // A backslash before a line break ends the paragraph;
                    // TextEdit writes every one this way.
                    if (n == b'\r' || n == b'\n') && !st.0 {
                        if open_b {
                            out.push_str("</b>");
                            open_b = false;
                        }
                        if open_i {
                            out.push_str("</i>");
                            open_i = false;
                        }
                        out.push_str("</p><p>");
                    }
                    i += 1;
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                let start = i;
                while i < b.len() && !matches!(b[i], b'{' | b'}' | b'\\' | b'\r' | b'\n') {
                    i += 1;
                }
                let mut chunk = &b[start..i];
                while pending_skip > 0 && !chunk.is_empty() {
                    chunk = &chunk[1..];
                    pending_skip -= 1;
                }
                let s: String = chunk.iter().map(|&c| cp1252(c)).collect();
                let st = *stack.last().unwrap();
                text(&s, &st, &mut out, &mut open_b, &mut open_i);
            }
        }
    }
    if open_b {
        out.push_str("</b>");
    }
    if open_i {
        out.push_str("</i>");
    }
    out.push_str("</p>");
    out.replace("<p></p>", "")
}

/// Windows-1252 to a char (the usual RTF and legacy Word code page).
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š',
        '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

// ---------------------------------------------------------------------------
// Legacy binary Office (OLE): text only, best effort.

fn ole_stream(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let mut c = cfb::open(path).map_err(|e| e.to_string())?;
    let mut s = c.open_stream(name).map_err(|_| format!("no {name} stream"))?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).map_err(|e| e.to_string())?;
    Ok(v)
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Word 97–2003: the document text from the piece table.
pub fn word97_text(path: &Path) -> Result<String, String> {
    let word = ole_stream(path, "WordDocument")?;
    let flags = u16_at(&word, 0x0A).ok_or("short WordDocument stream")?;
    if flags & 0x0100 != 0 {
        return Err("this Word file is encrypted".into());
    }
    let table = ole_stream(path, if flags & 0x0200 != 0 { "1Table" } else { "0Table" })?;
    let fc_clx = u32_at(&word, 0x01A2).ok_or("short FIB")? as usize;
    let lcb_clx = u32_at(&word, 0x01A6).ok_or("short FIB")? as usize;
    let clx = table.get(fc_clx..fc_clx + lcb_clx).ok_or("bad piece table position")?;
    let mut i = 0;
    // Skip Prc blocks (type 1), find the Pcdt (type 2).
    while i < clx.len() && clx[i] == 1 {
        i += 3 + u16_at(clx, i + 1).unwrap_or(0) as usize;
    }
    if clx.get(i) != Some(&2) {
        return Err("no piece table".into());
    }
    let lcb = u32_at(clx, i + 1).ok_or("bad piece table")? as usize;
    let plc = clx.get(i + 5..i + 5 + lcb).ok_or("bad piece table")?;
    let n = lcb.saturating_sub(4) / 12;
    let mut text = String::new();
    for k in 0..n {
        let (cp0, cp1) = (u32_at(plc, k * 4).unwrap_or(0), u32_at(plc, k * 4 + 4).unwrap_or(0));
        let pcd = (n + 1) * 4 + k * 8;
        let fc = u32_at(plc, pcd + 2).unwrap_or(0);
        let len = cp1.saturating_sub(cp0) as usize;
        if fc & 0x4000_0000 != 0 {
            let off = ((fc & !0x4000_0000) / 2) as usize;
            if let Some(bytes) = word.get(off..off + len) {
                text.extend(bytes.iter().map(|&c| cp1252(c)));
            }
        } else if let Some(bytes) = word.get(fc as usize..fc as usize + len * 2) {
            let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            text.push_str(&String::from_utf16_lossy(&units));
        }
    }
    // \r ends paragraphs, \x07 ends table cells, \x0b is a line break;
    // other control characters are field marks and such.
    Ok(text
        .chars()
        .map(|c| match c {
            '\r' | '\x0b' => '\n',
            '\x07' => '\t',
            c if (c as u32) < 0x20 && c != '\t' => '\u{0}',
            c => c,
        })
        .filter(|&c| c != '\u{0}')
        .collect())
}

/// PowerPoint 97–2003: slide text from the text atoms, one section per slide.
pub fn ppt97_html(path: &Path) -> Result<String, String> {
    let s = ole_stream(path, "PowerPoint Document")?;
    let mut slides: Vec<Vec<String>> = Vec::new();
    let mut outline: Vec<Vec<String>> = Vec::new();
    /// Each record in `b`: its version and instance, type and contents.
    fn records(b: &[u8]) -> impl Iterator<Item = (u16, u16, &[u8])> {
        let mut i = 0;
        std::iter::from_fn(move || {
            let h = b.get(i..i + 8)?;
            let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
            let body = &b[i + 8..i.saturating_add(8).saturating_add(len).min(b.len())];
            i = i.saturating_add(8).saturating_add(len);
            Some((u16::from_le_bytes([h[0], h[1]]), u16::from_le_bytes([h[2], h[3]]), body))
        })
    }
    fn atom_text(kind: u16, body: &[u8]) -> Option<String> {
        match kind {
            0x0FA0 => {
                let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Some(String::from_utf16_lossy(&units))
            }
            0x0FA8 => Some(body.iter().map(|&c| cp1252(c)).collect()),
            _ => None,
        }
    }
    // Walk records; containers (version 0xF) are entered, not skipped.
    fn walk(b: &[u8], slides: &mut Vec<Vec<String>>, outline: &mut Vec<Vec<String>>, depth: u32) {
        // Real files nest a few levels; a crafted one would overflow the stack.
        if depth > 64 {
            return;
        }
        for (ver_inst, kind, body) in records(b) {
            match kind {
                0x03EE => {
                    slides.push(Vec::new());
                    walk(body, slides, outline, depth + 1);
                }
                // The slides' own list (not the masters' or notes'): a marker
                // per slide, each followed by that slide's placeholder text.
                0x0FF0 if ver_inst >> 4 == 0 => {
                    outline.clear();
                    for (_, kind, body) in records(body) {
                        if kind == 0x03F3 {
                            outline.push(Vec::new());
                        } else if let (Some(t), Some(slide)) = (atom_text(kind, body), outline.last_mut()) {
                            slide.push(t);
                        }
                    }
                }
                0x03F8 | 0x0FF0 | 0x03F0 => {} // masters, notes: skip
                _ => match atom_text(kind, body) {
                    Some(t) => {
                        if let Some(slide) = slides.last_mut() {
                            slide.push(t);
                        }
                    }
                    None if ver_inst & 0x000F == 0x000F => walk(body, slides, outline, depth + 1),
                    None => {}
                },
            }
        }
    }
    walk(&s, &mut slides, &mut outline, 0);
    slides.resize(slides.len().max(outline.len()), Vec::new());
    for (slide, mut titles) in slides.iter_mut().zip(outline) {
        titles.append(slide);
        *slide = titles;
    }
    slides.retain(|s| !s.is_empty());
    if slides.is_empty() {
        return Err("no slide text found".into());
    }
    Ok(slides
        .iter()
        .enumerate()
        .map(|(k, texts)| {
            let body: String = texts.iter().flat_map(|t| t.split('\r')).filter(|t| !t.trim().is_empty()).map(|t| format!("<p>{}</p>", esc(t))).collect();
            format!("<section class=slide><p class=note>Slide {}</p>{body}</section>", k + 1)
        })
        .collect())
}

// ---------------------------------------------------------------------------
// PDF

/// Page sizes and rendering, on a worker thread that owns the document.
pub mod pdf {
    use std::path::Path;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

    pub struct Rendered {
        pub page: usize,
        pub width: u32,
        pub rgba: Vec<u8>,
        pub height: u32,
    }

    /// A loaded document: its page sizes (points), and a worker that renders
    /// pages on request.
    pub struct Pdf {
        pub sizes: Vec<(f32, f32)>,
        requests: Sender<(usize, u32)>,
        pub results: Receiver<Result<Rendered, String>>,
    }

    fn load(path: &Path, password: Option<&str>) -> windows::core::Result<PdfDocument> {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
        match password {
            Some(p) => PdfDocument::LoadFromFileWithPasswordAsync(&file, &HSTRING::from(p))?.join(),
            None => PdfDocument::LoadFromFileAsync(&file)?.join(),
        }
    }

    impl Pdf {
        /// Opens `path` on a new worker thread. `on_ready` is called (from
        /// that thread) after each page is rendered.
        pub fn open(path: &Path, password: Option<&str>, on_ready: impl Fn() + Send + 'static) -> Result<Pdf, String> {
            let (req_tx, req_rx) = channel::<(usize, u32)>();
            let (res_tx, res_rx) = channel();
            let (meta_tx, meta_rx) = channel();
            let (path, password) = (path.to_path_buf(), password.map(str::to_string));
            std::thread::Builder::new()
                .name("pdf".into())
                .spawn(move || {
                    let doc = match load(&path, password.as_deref()) {
                        Ok(d) => d,
                        Err(e) => {
                            let _ = meta_tx.send(Err(e.message().to_string()));
                            return;
                        }
                    };
                    let n = doc.PageCount().unwrap_or(0) as usize;
                    let sizes: Vec<(f32, f32)> = (0..n)
                        .map(|i| doc.GetPage(i as u32).and_then(|p| p.Size()).map(|s| (s.Width, s.Height)).unwrap_or((612.0, 792.0)))
                        .collect();
                    let _ = meta_tx.send(Ok(sizes));
                    while let Ok((page, width)) = req_rx.recv() {
                        let _ = res_tx.send(render(&doc, page, width).map_err(|e| e.message().to_string()));
                        on_ready();
                    }
                })
                .map_err(|e| e.to_string())?;
            let sizes = meta_rx.recv().map_err(|_| "the pdf worker stopped".to_string())??;
            Ok(Pdf { sizes, requests: req_tx, results: res_rx })
        }

        pub fn request(&self, page: usize, width: u32) {
            let _ = self.requests.send((page, width));
        }
    }

    fn render(doc: &PdfDocument, index: usize, width: u32) -> windows::core::Result<Rendered> {
        let page = doc.GetPage(index as u32)?;
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth(width)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)?.join()?;
        let size = stream.Size()? as u32;
        let input = stream.GetInputStreamAt(0)?;
        let reader = DataReader::CreateDataReader(&input)?;
        reader.LoadAsync(size)?.join()?;
        let mut png = vec![0u8; size as usize];
        reader.ReadBytes(&mut png)?;
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map_err(|e| windows::core::Error::new(windows::core::HRESULT(0x8000_4005u32 as i32), e.to_string()))?
            .to_rgba8();
        let (w, h) = (img.width(), img.height());
        Ok(Rendered { page: index, width: w, height: h, rgba: img.into_raw() })
    }
}

#[cfg(test)]
mod tests;

// ---------------------------------------------------------------------------
// The PDF view: pages one under another, fit to width, rendered on demand.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Vec2};

pub struct PdfView {
    pdf: pdf::Pdf,
    pages: HashMap<usize, (u32, egui::TextureHandle)>,
    asked: HashMap<usize, u32>,
    /// Scroll position from the top of page 1, in points.
    scroll: f32,
    pub rendered_any: bool,
}

const GAP: f32 = 12.0;

impl PdfView {
    pub fn new(pdf: pdf::Pdf) -> PdfView {
        PdfView { pdf, pages: HashMap::new(), asked: HashMap::new(), scroll: 0.0, rendered_any: false }
    }

    pub fn page_count(&self) -> usize {
        self.pdf.sizes.len()
    }

    /// Page width in points for this view and zoom factor.
    fn page_width(&self, rect: Rect, zoom: f32) -> f32 {
        ((rect.width() - 48.0) * zoom).clamp(120.0, 6000.0)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, zoom: f32) {
        // Collect finished renders.
        while let Ok(r) = self.pdf.results.try_recv() {
            if let Ok(r) = r {
                let img = egui::ColorImage::from_rgba_unmultiplied([r.width as usize, r.height as usize], &r.rgba);
                let tex = ui.ctx().load_texture(format!("pdf-page-{}", r.page), img, egui::TextureOptions::LINEAR);
                self.pages.insert(r.page, (r.width, tex));
                self.rendered_any = true;
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        let w = self.page_width(rect, zoom);
        let heights: Vec<f32> = self.pdf.sizes.iter().map(|(pw, ph)| w * ph / pw.max(1.0)).collect();
        let total: f32 = heights.iter().sum::<f32>() + GAP * (heights.len() as f32 + 1.0);

        let resp = ui.interact(rect, ui.scope_id().with("pdf"), Sense::click_and_drag());
        let (wheel, pgdn, pgup, home, end, down, up) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.key_pressed(egui::Key::PageDown) || i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::End),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
            )
        });
        if resp.hovered() {
            self.scroll -= wheel;
        }
        if resp.dragged() {
            self.scroll -= resp.drag_delta().y;
        }
        let view_h = rect.height();
        self.scroll += (pgdn as i32 - pgup as i32) as f32 * (view_h - 40.0) + (down as i32 - up as i32) as f32 * 60.0;
        if home {
            self.scroll = 0.0;
        }
        if end {
            self.scroll = total;
        }
        self.scroll = self.scroll.clamp(0.0, (total - view_h).max(0.0));

        let painter = ui.painter_at(rect);
        let x = rect.center().x - w / 2.0;
        let mut y = rect.min.y + GAP - self.scroll;
        let mut current = 0;
        for (i, h) in heights.iter().enumerate() {
            let page_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, *h));
            if page_rect.min.y <= rect.center().y {
                current = i;
            }
            if page_rect.max.y >= rect.min.y - view_h && page_rect.min.y <= rect.max.y + view_h {
                // Visible or near: make sure a render at this width exists.
                let want = (w * ppp).round() as u32;
                let have = self.pages.get(&i).map(|p| p.0);
                let close_enough = have.is_some_and(|h| (h as f32 - want as f32).abs() / (want as f32) < 0.2);
                if !close_enough && self.asked.get(&i) != Some(&want) {
                    self.asked.insert(i, want);
                    self.pdf.request(i, want);
                }
                painter.rect_filled(page_rect, 0.0, Color32::WHITE);
                if let Some((_, tex)) = self.pages.get(&i) {
                    painter.image(tex.id(), page_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
            } else if let Some(p) = self.pages.get(&i) {
                // Far away: forget big textures to keep memory flat.
                if p.0 > 0 && (page_rect.max.y < rect.min.y - 4.0 * view_h || page_rect.min.y > rect.max.y + 4.0 * view_h) {
                    self.pages.remove(&i);
                    self.asked.remove(&i);
                }
            }
            y += h + GAP;
        }
        let label = format!("page {} of {}", current + 1, heights.len());
        let galley = painter.layout_no_wrap(label, FontId::monospace(12.0), Color32::from_gray(200));
        let pos = rect.left_bottom() + Vec2::new(12.0, -10.0 - galley.size().y);
        painter.rect_filled(Rect::from_min_size(pos - Vec2::new(4.0, 2.0), galley.size() + Vec2::new(8.0, 4.0)), 0.0, Color32::from_black_alpha(170));
        painter.galley(pos, galley, Color32::from_gray(200));
    }
}