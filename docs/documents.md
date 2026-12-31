<!-- pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE -->
# Documents (v0.5)

Documents get the same rule as web pages: **shown, never run, never online**. Windows has it from the `documents` branch.

| Format | How it's shown |
| --- | --- |
| pdf | Windows' own renderer (`Windows.Data.Pdf`) draws each page to an image. Pages sit one under another, fitted to the window; zoom scales the page width. Only pages near the view are rendered, and far-away pages are dropped to keep memory flat. A `page N of M` line sits bottom left. |
| docx, odt | turned into plain HTML by pry: headings, paragraphs, bold/italic/underline, lists (as bullets), tables, line breaks and pictures (served from inside the file) |
| pptx, odp | one box per slide, in slide order: its text and pictures |
| xlsx, xls, ods | one table per sheet ([calamine](https://crates.io/crates/calamine)), up to 5000 rows × 200 columns each, with a note when cut |
| rtf | pry's own small RTF reader: text, paragraphs, bold, italic, special characters. Font tables, pictures and field codes are skipped |
| doc (Word 97–2003) | text from the document's piece table, as paragraphs. Best effort: no formatting or pictures. Encrypted files say so |
| ppt (PowerPoint 97–2003) | slide text from the text records, one box per slide. Master-slide placeholders and notes are left out |
| epub | a contents page from the book's spine. Chapters open straight out of the zip, with their own styles and pictures |

Everything except PDF is shown through the HTML viewer, so its rules apply: JavaScript off, a CSP that blocks every network request, and links out of the file not followed. Text that looks like markup stays text (it's escaped). PDF never touches a browser engine at all.

- A file is treated as a document by its contents plus extension: `%PDF-` is pdf; a zip is docx/xlsx/pptx/odt/ods/odp/epub only if the part that format needs is inside; an OLE file is doc/xls/ppt by extension; `{\rtf` is rtf. Documents are checked before archives, since office files are zips underneath.
- If conversion fails, the file opens as hex (rtf as text) with the reason on top.
- The bar shows zoom. `source` isn't offered for converted documents, because it would only show pry's own HTML.
- Password-protected PDFs aren't opened yet: they show the reason.

## macOS

PDFKit (`PDFView`, or `PDFPage.thumbnail(of:for:)` for the same page-image approach) in place of Windows.Data.Pdf. The HTML conversions are plain code and can be shared or ported as they are. Show them in the same locked-down WKWebView as v0.2.
