// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import PDFKit

/// PDFKit lets a form be filled in, and pry has no way to save one: whatever was
/// typed would be gone on close without a word. So the fields are read-only.
public enum PDFForms {
    public static func lock(_ document: PDFDocument) {
        // Only a form is walked: other documents, however long, cost nothing here.
        var form: CGPDFDictionaryRef?
        guard let catalog = document.documentRef?.catalog, CGPDFDictionaryGetDictionary(catalog, "AcroForm", &form) else { return }
        for i in 0..<document.pageCount {
            document.page(at: i)?.annotations.forEach { $0.isReadOnly = true }
        }
    }
}
