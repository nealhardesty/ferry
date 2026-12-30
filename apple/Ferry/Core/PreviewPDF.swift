#if DEBUG
    import PDFKit
    import UIKit

    /// The preview's PDFs, made on demand: three plain pages, or what the
    /// reader's tests ask for by name.
    enum PreviewPDF {
        static func data(named name: String) -> Data {
            let title = FileNames.split(name).stem
            switch title {
            case "Long book": return book(pages: 240)
            case "Wide margins": return book(pages: 12, margin: 170)
            case "Locked": return locked(book(pages: 8))
            case "Damaged": return Data("%PDF-1.7\nthis is where it was cut off".utf8)
            case "Scripted": return scripted()
            default: return leaflet(titled: title)
            }
        }

        static func leaflet(titled title: String) -> Data {
            let page = CGRect(x: 0, y: 0, width: 612, height: 792)
            return UIGraphicsPDFRenderer(bounds: page).pdfData { context in
                for number in 1...3 {
                    context.beginPage()
                    (title as NSString).draw(at: CGPoint(x: 72, y: 72), withAttributes: heading(28))
                    ("Page \(number) of 3" as NSString).draw(at: CGPoint(x: 72, y: 112), withAttributes: body)
                    (PreviewContent.plainText as NSString).draw(
                        in: page.insetBy(dx: 72, dy: 150), withAttributes: body)
                }
            }
        }

        /// A book of A5 pages: a title page, ten pages to a chapter, each
        /// with its number, a table of contents, and a link on the title page
        /// to chapter 3 and one to a website.
        static func book(pages: Int, margin: CGFloat = 44) -> Data {
            let page = CGRect(x: 0, y: 0, width: 420, height: 595)
            let made = UIGraphicsPDFRenderer(bounds: page).pdfData { context in
                for number in 1...pages {
                    context.beginPage()
                    let area = page.insetBy(dx: margin, dy: margin)
                    if number == 1 {
                        UIColor(hue: 0.58, saturation: 0.5, brightness: 0.5, alpha: 1).setFill()
                        context.fill(CGRect(x: area.minX, y: area.minY, width: area.width, height: 120))
                        ("The Long Crossing" as NSString).draw(
                            at: CGPoint(x: area.minX, y: area.minY + 150), withAttributes: heading(26))
                        ("Go to chapter 3" as NSString).draw(
                            at: CGPoint(x: area.minX, y: area.minY + 220), withAttributes: link)
                        ("Visit example.com" as NSString).draw(
                            at: CGPoint(x: area.minX, y: area.minY + 260), withAttributes: link)
                        continue
                    }
                    let chapter = (number - 2) / 10 + 1
                    let head = (number - 2) % 10 == 0 ? "Chapter \(chapter)" : "The Long Crossing"
                    (head as NSString).draw(at: area.origin, withAttributes: heading(18))
                    let words = Array(repeating: PreviewContent.plainText, count: 2).joined(separator: "\n\n")
                    let marked = number == 57 ? "A narwhal was seen here.\n\n" + words : words
                    (marked as NSString).draw(
                        in: CGRect(x: area.minX, y: area.minY + 40, width: area.width, height: area.height - 80),
                        withAttributes: body)
                    ("\(number)" as NSString).draw(
                        at: CGPoint(x: area.midX - 6, y: area.maxY - 14), withAttributes: body)
                }
            }
            guard let document = PDFDocument(data: made) else { return made }
            let top = PDFOutline()
            var chapter = 1
            for index in stride(from: 1, to: pages, by: 10) {
                guard let page = document.page(at: index) else { continue }
                let entry = PDFOutline()
                entry.label = "Chapter \(chapter)"
                entry.destination = PDFDestination(page: page, at: CGPoint(x: 0, y: 595))
                top.insertChild(entry, at: top.numberOfChildren)
                chapter += 1
            }
            document.outlineRoot = top
            if let first = document.page(at: 0) {
                let far = min(21, pages - 1)
                let inside = PDFAnnotation(
                    bounds: CGRect(x: margin, y: 595 - margin - 242, width: 150, height: 24), forType: .link,
                    withProperties: nil)
                if let target = document.page(at: far) {
                    inside.action = PDFActionGoTo(
                        destination: PDFDestination(page: target, at: CGPoint(x: 0, y: 595)))
                }
                let outside = PDFAnnotation(
                    bounds: CGRect(x: margin, y: 595 - margin - 282, width: 150, height: 24), forType: .link,
                    withProperties: nil)
                outside.url = URL(string: "https://example.com/")
                first.addAnnotation(inside)
                first.addAnnotation(outside)
            }
            return document.dataRepresentation() ?? made
        }

        /// Its password is "harbour".
        static func locked(_ data: Data) -> Data {
            let options: [PDFDocumentWriteOption: Any] = [
                .userPasswordOption: "harbour", .ownerPasswordOption: "harbour-master",
            ]
            return PDFDocument(data: data)?.dataRepresentation(options: options) ?? data
        }

        /// One that asks to run a script and to open a website as it is
        /// opened. Written by hand: nothing makes such a file by accident.
        static func scripted() -> Data {
            let objects = [
                "<</Type/Catalog/Pages 2 0 R/OpenAction 5 0 R/Names<</JavaScript<</Names[(a) 6 0 R]>>>>>>",
                "<</Type/Pages/Kids[3 0 R]/Count 1>>",
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 420 595]/Contents 4 0 R/Resources<</Font<</F1 7 0 R>>>>"
                    + "/AA<</O 5 0 R>>>>",
                "<</Length 53>>\nstream\nBT /F1 24 Tf 60 400 Td (It asks to open a site) Tj ET \nendstream",
                "<</S/URI/URI(https://example.com/opened)/Next 6 0 R>>",
                "<</S/JavaScript/JS(app.alert\\(\"run\"\\); app.launchURL\\(\"https://example.com/script\"\\);)>>",
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
            ]
            var text = "%PDF-1.7\n"
            var offsets: [Int] = []
            for (index, object) in objects.enumerated() {
                offsets.append(text.utf8.count)
                text += "\(index + 1) 0 obj\n\(object)\nendobj\n"
            }
            let start = text.utf8.count
            text += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
            for offset in offsets { text += String(format: "%010d 00000 n \n", offset) }
            text += "trailer\n<</Size \(objects.count + 1)/Root 1 0 R>>\nstartxref\n\(start)\n%%EOF\n"
            return Data(text.utf8)
        }

        private static func heading(_ size: CGFloat) -> [NSAttributedString.Key: Any] {
            [.font: UIFont.boldSystemFont(ofSize: size), .foregroundColor: UIColor.black]
        }

        private static var body: [NSAttributedString.Key: Any] {
            [.font: UIFont.systemFont(ofSize: 13), .foregroundColor: UIColor.darkGray]
        }

        private static var link: [NSAttributedString.Key: Any] {
            [.font: UIFont.systemFont(ofSize: 15), .foregroundColor: UIColor.blue]
        }
    }
#endif
