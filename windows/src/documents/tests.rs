// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
//! Each format is built here by hand, converted, and checked for its text.

use super::*;
use std::io::Write;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pry-doc-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn zip_of(path: &Path, parts: &[(&str, &[u8])]) {
    let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        w.start_file(*name, o).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap();
}

fn detect_doc(path: &Path) -> Option<Doc> {
    let head = std::fs::read(path).unwrap();
    let ext = path.extension().unwrap().to_string_lossy().into_owned();
    let found = crate::detect::detect(&head[..head.len().min(crate::detect::HEAD_LEN)], &ext);
    Doc::from(found.name, &ext, &head, path)
}

#[test]
fn docx_headings_bold_tables_and_images() {
    let d = dir("docx");
    let p = d.join("letter.docx");
    let doc = br#"<?xml version="1.0"?><w:document xmlns:w="w" xmlns:a="a" xmlns:r="r"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Title &amp; more</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r><w:r><w:t xml:space="preserve"> plain</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:drawing><a:blip r:embed="rId9"/></w:drawing></w:r></w:p>
<w:p><w:r><w:t>&lt;script&gt;alert(1)&lt;/script&gt;</w:t></w:r></w:p></w:body></w:document>"#;
    let rels = br#"<Relationships><Relationship Id="rId9" Target="media/pic one.png"/></Relationships>"#;
    zip_of(&p, &[("word/document.xml", doc), ("word/_rels/document.xml.rels", rels), ("word/media/pic one.png", b"PNG")]);
    assert_eq!(detect_doc(&p), Some(Doc::Docx));
    let g = generate(Doc::Docx, &p).unwrap();
    assert!(g.html.contains("<h1>Title &amp; more</h1>"), "{}", g.html);
    assert!(g.html.contains("<b>bold</b> plain"), "{}", g.html);
    assert!(g.html.contains("<table><tr><td><p>cell</p></td></tr></table>"), "{}", g.html);
    assert!(g.html.contains("<img src=\"/word/media/pic%20one.png\""), "{}", g.html);
    // Text that looks like markup stays text.
    assert!(g.html.contains("&lt;script&gt;") && !g.html.contains("<script>"), "{}", g.html);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn xlsx_becomes_a_table() {
    let d = dir("xlsx");
    let p = d.join("sheet.xlsx");
    zip_of(
        &p,
        &[
            ("[Content_Types].xml", br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#),
            ("_rels/.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
            ("xl/workbook.xml", br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/worksheets/sheet1.xml", br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>rent</t></is></c><c r="B1"><v>1200</v></c></row></sheetData></worksheet>"#),
        ],
    );
    assert_eq!(detect_doc(&p), Some(Doc::Xlsx));
    let g = generate(Doc::Xlsx, &p).unwrap();
    assert!(g.html.contains("<h2>Budget</h2>"), "{}", g.html);
    assert!(g.html.contains("<td>rent</td><td>1200</td>"), "{}", g.html);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn pptx_slides_in_order() {
    let d = dir("pptx");
    let p = d.join("talk.pptx");
    let s = |t: &str| format!(r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>"#);
    let (s1, s2, s10) = (s("first"), s("second"), s("tenth"));
    zip_of(&p, &[("ppt/presentation.xml", b"<p/>"), ("ppt/slides/slide10.xml", s10.as_bytes()), ("ppt/slides/slide2.xml", s2.as_bytes()), ("ppt/slides/slide1.xml", s1.as_bytes())]);
    assert_eq!(detect_doc(&p), Some(Doc::Pptx));
    let g = generate(Doc::Pptx, &p).unwrap();
    let (a, b, c) = (g.html.find("first").unwrap(), g.html.find("second").unwrap(), g.html.find("tenth").unwrap());
    assert!(a < b && b < c, "slides out of order");
    assert!(g.html.contains("Slide 10"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn odt_headings_lists_and_spaces() {
    let d = dir("odt");
    let p = d.join("notes.odt");
    let c = br#"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:draw="d" xmlns:xlink="x"><office:body><office:text>
<text:h text:outline-level="2">Plan</text:h><text:p>a<text:s text:c="3"/>b<text:line-break/>c</text:p>
<text:list><text:list-item><text:p>one</text:p></text:list-item></text:list>
<draw:frame><draw:image xlink:href="Pictures/x.png"/></draw:frame></office:text></office:body></office:document-content>"#;
    zip_of(&p, &[("mimetype", b"application/vnd.oasis.opendocument.text"), ("content.xml", c)]);
    assert_eq!(detect_doc(&p), Some(Doc::Odt));
    let g = generate(Doc::Odt, &p).unwrap();
    assert!(g.html.contains("<h2>Plan</h2>"), "{}", g.html);
    assert!(g.html.contains("<p>a   b<br>c</p>"), "{}", g.html);
    assert!(g.html.contains("<ul><li><p>one</p></li></ul>"), "{}", g.html);
    assert!(g.html.contains("<img src=\"/Pictures/x.png\""), "{}", g.html);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn epub_contents_page_follows_the_spine() {
    let d = dir("epub");
    let p = d.join("book.epub");
    zip_of(
        &p,
        &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#),
            ("OEBPS/content.opf", br#"<package><metadata><dc:title xmlns:dc="dc">A Book</dc:title></metadata><manifest><item id="c2" href="ch%202.xhtml"/><item id="c1" href="ch1.xhtml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#),
            ("OEBPS/ch1.xhtml", b"<html><body>one</body></html>"),
            ("OEBPS/ch 2.xhtml", b"<html><body>two</body></html>"),
        ],
    );
    assert_eq!(detect_doc(&p), Some(Doc::Epub));
    let g = generate(Doc::Epub, &p).unwrap();
    assert!(g.html.contains("<h1>A Book</h1>"));
    let (one, two) = (g.html.find("/OEBPS/ch1.xhtml").unwrap(), g.html.find("/OEBPS/ch%202.xhtml").unwrap());
    assert!(one < two, "spine order");
    assert_eq!(g.zip.as_deref(), Some(p.as_path()));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn rtf_text_and_styles() {
    let html = rtf_to_html(br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator x;}Hello \b bold\b0  caf\'e9 \u8364?\par Next line}");
    assert!(html.contains("Hello <b>bold</b> café €"), "{html}");
    assert!(html.contains("</p><p>Next line"), "{html}");
    assert!(!html.contains("Arial") && !html.contains("generator"), "{html}");
    let d = dir("rtf");
    let p = d.join("memo.rtf");
    std::fs::write(&p, br"{\rtf1 hi}").unwrap();
    assert_eq!(detect_doc(&p), Some(Doc::Rtf));
    std::fs::remove_dir_all(&d).unwrap();
}

/// A one-page PDF with a line of text, written with correct xref offsets.
fn tiny_pdf() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        {
            let s = "BT /F1 18 Tf 20 40 Td (Hello pry) Tj ET";
            format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len())
        },
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn pdf_renders_through_windows() {
    let d = dir("pdf");
    let p = d.join("one.pdf");
    std::fs::write(&p, tiny_pdf()).unwrap();
    assert_eq!(detect_doc(&p), Some(Doc::Pdf));
    let doc = pdf::Pdf::open(&p, None, || {}).expect("Windows.Data.Pdf opens it");
    assert_eq!(doc.sizes.len(), 1);
    // Windows reports sizes in DIPs (96 per inch), not points; the shape is what matters.
    let (w, h) = doc.sizes[0];
    assert!((w / h - 2.0).abs() < 0.01, "{w} x {h}");
    doc.request(0, 400);
    let r = doc.results.recv_timeout(std::time::Duration::from_secs(20)).expect("rendered in time").expect("render ok");
    assert_eq!((r.width, r.height), (400, 200));
    // Text was drawn: some pixels aren't white.
    assert!(r.rgba.chunks_exact(4).any(|px| px[0] < 128), "page is blank");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn paths_resolve() {
    assert_eq!(resolve("ppt/slides", "../media/a.png"), "ppt/media/a.png");
    assert_eq!(resolve("word", "media/a.png"), "word/media/a.png");
    assert_eq!(resolve("word", "/abs/x.png"), "abs/x.png");
    assert_eq!(res_url("OEBPS/ch 2.xhtml"), "/OEBPS/ch%202.xhtml");
}

fn ole_of(path: &Path, streams: &[(&str, &[u8])]) {
    let mut c = cfb::create(path).unwrap();
    for (name, data) in streams {
        c.create_stream(name).unwrap().write_all(data).unwrap();
    }
}

#[test]
fn crafted_legacy_office_files_neither_hang_nor_crash() {
    let d = dir("crafted");
    // A piece table of length 0.
    let mut word = vec![0u8; 0x1AA];
    word[0x1A6] = 5;
    let doc = d.join("a.doc");
    ole_of(&doc, &[("WordDocument", &word), ("0Table", &[2, 0, 0, 0, 0])]);
    assert_eq!(word97_text(&doc).unwrap(), "");
    // Containers nested 200,000 deep.
    let n = 200_000u32;
    let mut nest = Vec::new();
    for i in 0..n {
        nest.extend_from_slice(&[0x0F, 0, 0, 0]);
        nest.extend_from_slice(&((n - 1 - i) * 8).to_le_bytes());
    }
    let ppt = d.join("a.ppt");
    ole_of(&ppt, &[("PowerPoint Document", &nest)]);
    assert!(ppt97_html(&ppt).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn old_powerpoint_titles_come_from_the_slide_list() {
    fn record(ver_inst: u16, kind: u16, body: &[u8]) -> Vec<u8> {
        let mut r = Vec::new();
        r.extend_from_slice(&ver_inst.to_le_bytes());
        r.extend_from_slice(&kind.to_le_bytes());
        r.extend_from_slice(&(body.len() as u32).to_le_bytes());
        r.extend_from_slice(body);
        r
    }
    let list = [record(0, 0x03F3, &[0; 4]), record(0, 0x0FA8, b"First title"), record(0, 0x03F3, &[0; 4]), record(0, 0x0FA8, b"Second title")].concat();
    let slide = record(0x0F, 0x03EE, &record(0, 0x0FA8, b"a text box"));
    let stream = [record(0x0F, 0x0FF0, &list), record(0x0F, 0x03EE, &[]), slide].concat();
    let d = dir("ppt-list");
    let p = d.join("talk.ppt");
    ole_of(&p, &[("PowerPoint Document", &stream)]);
    let html = ppt97_html(&p).unwrap();
    let at = |t: &str| html.find(t).unwrap();
    assert!(at("First title") < at("Slide 2") && at("Slide 2") < at("Second title") && at("Second title") < at("a text box"), "{html}");
}

#[test]
fn rtf_from_textedit_keeps_its_paragraphs() {
    let html = rtf_to_html(b"{\\rtf1 one\\\ntwo}");
    assert!(html.contains("one</p><p>two"), "{html}");
}

#[test]
fn spreadsheet_dates_read_as_dates() {
    use calamine::{Data, ExcelDateTime, ExcelDateTimeType};
    let date = |v, kind| cell_text(&Data::DateTime(ExcelDateTime::new(v, kind, false)));
    assert_eq!(date(45291.0, ExcelDateTimeType::DateTime), "2023-12-31");
    assert_eq!(date(45291.5, ExcelDateTimeType::DateTime), "2023-12-31 12:00");
    assert_eq!(date(0.25, ExcelDateTimeType::DateTime), "06:00");
    assert_eq!(date(1.5, ExcelDateTimeType::TimeDelta), "36:00:00");
}
