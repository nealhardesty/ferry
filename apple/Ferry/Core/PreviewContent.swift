#if DEBUG
    import Foundation
    import UIKit

    /// The bytes of the preview's files, made on demand: pictures drawn from
    /// the file's name, a small PDF, a tone to play, and text of each kind the
    /// editor colours.
    enum PreviewContent {
        static func data(named name: String) -> Data {
            switch FileNames.extension(of: name) {
            case "png", "jpg", "jpeg", "heic", "gif": picture(named: name)
            case "pdf": pdf(titled: FileNames.split(name).stem)
            case "wav": tone()
            case "md": Data(markdown.utf8)
            case "swift": Data(swift.utf8)
            case "json": Data(json.utf8)
            case "html": Data(html.utf8)
            case "csv": Data(csv.utf8)
            default: Data(plainText.utf8)
            }
        }

        /// A sea, a sky and a sun whose colours come from the name, so each
        /// picture is its own and the same at every launch.
        static func picture(named name: String, side: CGFloat = 900) -> Data {
            var seed: UInt64 = 1_469_598_103_934_665_603
            for byte in name.utf8 { seed = (seed ^ UInt64(byte)) &* 1_099_511_628_211 }
            func unit(_ shift: UInt64) -> CGFloat { CGFloat((seed >> shift) & 0xFF) / 255 }
            let size = CGSize(width: side, height: side * (0.7 + unit(40) * 0.6))
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            format.opaque = true
            return UIGraphicsImageRenderer(size: size, format: format).pngData { context in
                let hue = unit(8)
                let sky = [
                    UIColor(hue: hue, saturation: 0.35, brightness: 0.98, alpha: 1).cgColor,
                    UIColor(
                        hue: (hue + 0.08).truncatingRemainder(dividingBy: 1), saturation: 0.55, brightness: 0.8,
                        alpha: 1
                    )
                    .cgColor,
                ]
                let space = CGColorSpaceCreateDeviceRGB()
                if let gradient = CGGradient(colorsSpace: space, colors: sky as CFArray, locations: [0, 1]) {
                    context.cgContext.drawLinearGradient(
                        gradient, start: .zero, end: CGPoint(x: 0, y: size.height), options: [])
                }
                let horizon = size.height * (0.55 + unit(16) * 0.2)
                UIColor(white: 1, alpha: 0.85).setFill()
                let sun = side * (0.08 + unit(24) * 0.08)
                context.cgContext.fillEllipse(
                    in: CGRect(
                        x: size.width * (0.2 + unit(32) * 0.6), y: horizon - sun * 2.2, width: sun * 2, height: sun * 2)
                )
                UIColor(hue: 0.58, saturation: 0.7, brightness: 0.35 + unit(48) * 0.2, alpha: 1).setFill()
                context.fill(CGRect(x: 0, y: horizon, width: size.width, height: size.height - horizon))
                UIColor(white: 1, alpha: 0.18).setFill()
                for band in 0..<6 {
                    let y = horizon + CGFloat(band * band) * size.height * 0.012 + 8
                    context.fill(
                        CGRect(x: size.width * unit(UInt64(band * 4)) * 0.5, y: y, width: size.width * 0.4, height: 3))
                }
            }
        }

        static func pdf(titled title: String) -> Data {
            let page = CGRect(x: 0, y: 0, width: 612, height: 792)
            return UIGraphicsPDFRenderer(bounds: page).pdfData { context in
                for number in 1...3 {
                    context.beginPage()
                    let heading: [NSAttributedString.Key: Any] = [.font: UIFont.boldSystemFont(ofSize: 28)]
                    let body: [NSAttributedString.Key: Any] = [
                        .font: UIFont.systemFont(ofSize: 13), .foregroundColor: UIColor.darkGray,
                    ]
                    (title as NSString).draw(at: CGPoint(x: 72, y: 72), withAttributes: heading)
                    ("Page \(number) of 3" as NSString).draw(at: CGPoint(x: 72, y: 112), withAttributes: body)
                    (plainText as NSString).draw(in: page.insetBy(dx: 72, dy: 150), withAttributes: body)
                }
            }
        }

        /// Three seconds of a bell-like tone, as a WAV file.
        static func tone() -> Data {
            let rate = 22_050
            let count = rate * 3
            var samples = Data(capacity: count * 2)
            for index in 0..<count {
                let time = Double(index) / Double(rate)
                let fade = exp(-time * 1.4)
                let value = (sin(2 * .pi * 440 * time) + 0.5 * sin(2 * .pi * 660 * time)) * fade * 0.4
                withUnsafeBytes(of: Int16(value * Double(Int16.max)).littleEndian) { samples.append(contentsOf: $0) }
            }
            var data = Data()
            func put(_ text: String) { data.append(Data(text.utf8)) }
            func put32(_ value: Int) { withUnsafeBytes(of: UInt32(value).littleEndian) { data.append(contentsOf: $0) } }
            func put16(_ value: Int) { withUnsafeBytes(of: UInt16(value).littleEndian) { data.append(contentsOf: $0) } }
            put("RIFF")
            put32(36 + samples.count)
            put("WAVEfmt ")
            put32(16)
            put16(1)
            put16(1)
            put32(rate)
            put32(rate * 2)
            put16(2)
            put16(16)
            put("data")
            put32(samples.count)
            data.append(samples)
            return data
        }

        static let plainText = """
            Crossing notes

            The 07:15 leaves from the east pier when the tide is under two metres,
            and from the west pier otherwise. Ask at the kiosk if the board is blank.

            Bring: tickets, a jacket, something to read.
            """

        static let markdown = """
            # Crossing log

            Notes from the **winter timetable**. The boat is the *Margaret*, built 1962.

            ## This week

            - Monday: calm, 34 minutes
            - Tuesday: fog, left 20 minutes late
            - Wednesday: `cancelled` (wind)

            ## Rules of thumb

            1. Nothing is lost.
            2. A first run never deletes.
            3. When in doubt, keep both.

            > A ferry does not hurry, and still it arrives.

            ```swift
            let crossing = Crossing(from: .eastPier, to: .island)
            crossing.depart(at: "07:15")
            ```

            See the [timetable](https://example.com/timetable) for the rest.
            """

        static let swift = """
            import Foundation

            /// One crossing of the harbour.
            struct Crossing: Codable {
                var from: Pier
                var to: Pier
                var minutes = 34

                // Fog adds a third to every crossing.
                func duration(inFog fog: Bool) -> Int {
                    fog ? minutes * 4 / 3 : minutes
                }
            }

            enum Pier: String, Codable {
                case east, west, island
            }

            let today = Crossing(from: .east, to: .island)
            print("Today's crossing takes \\(today.duration(inFog: false)) minutes")
            """

        static let json = """
            {
              "name": "ferry",
              "version": "0.2.0",
              "crossings": [
                { "from": "east", "to": "island", "minutes": 34 },
                { "from": "island", "to": "east", "minutes": 36 }
              ],
              "fog": false,
              "captain": null
            }
            """

        static let html = """
            <!doctype html>
            <html>
              <head>
                <meta charset="utf-8">
                <title>Harbour ferry</title>
                <style>body { font: -apple-system-body; margin: 2em; } h1 { color: #1c4e80; }</style>
              </head>
              <body>
                <h1>Harbour ferry</h1>
                <p>Leaves the east pier at <strong>07:15</strong>, every day but Sunday.</p>
                <script>document.title = "Scripts are on";</script>
              </body>
            </html>
            """

        static let csv = """
            day,high,low
            Monday,3.1,0.4
            Tuesday,3.0,0.5
            Wednesday,2.8,0.7
            Thursday,2.7,0.9
            """
    }
#endif
