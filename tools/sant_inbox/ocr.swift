// ocr.swift: print the text in a picture or the first pages of a PDF, with macOS Vision.
// Used by sant_inbox.py:  swift ocr.swift FILE   (needs the Xcode command line tools)
import Foundation
import PDFKit
import Vision
import AppKit

func text(_ img: CGImage) -> String {
    let req = VNRecognizeTextRequest()
    req.recognitionLevel = .accurate
    try? VNImageRequestHandler(cgImage: img).perform([req])
    return (req.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
}

let url = URL(fileURLWithPath: CommandLine.arguments[1])
var images: [CGImage] = []
if url.pathExtension.lowercased() == "pdf", let doc = PDFDocument(url: url) {
    for i in 0..<min(doc.pageCount, 2) {
        if let page = doc.page(at: i) {
            let box = page.bounds(for: .mediaBox)
            let thumb = page.thumbnail(of: NSSize(width: box.width * 2, height: box.height * 2), for: .mediaBox)
            if let cg = thumb.cgImage(forProposedRect: nil, context: nil, hints: nil) { images.append(cg) }
        }
    }
} else if let img = NSImage(contentsOf: url), let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) {
    images.append(cg)
}
print(images.map(text).joined(separator: "\n"))
