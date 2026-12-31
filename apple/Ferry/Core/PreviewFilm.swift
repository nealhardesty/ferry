#if DEBUG
    import AVFoundation
    import UIKit

    /// The preview's film, made on demand: two minutes that count their own
    /// tenths of a second, so that a picture of the screen says where it is
    /// and whether it moves. It has no sound.
    enum PreviewFilm {
        static func data() async throws -> Data {
            let file = FileManager.default.temporaryDirectory.appending(path: "film-\(UUID().uuidString).mp4")
            defer { try? FileManager.default.removeItem(at: file) }
            let size = CGSize(width: 480, height: 272)
            let writer = try AVAssetWriter(outputURL: file, fileType: .mp4)
            let input = AVAssetWriterInput(
                mediaType: .video,
                outputSettings: [
                    AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: size.width, AVVideoHeightKey: size.height,
                ])
            let pictures = writer.inputPixelBufferReceiver(for: input, pixelBufferAttributes: nil)
            try writer.start()
            writer.startSession(atSourceTime: .zero)
            let pool = try CVMutablePixelBuffer.Pool(
                pixelBufferAttributes: CVPixelBufferCreationAttributes(
                    pixelFormatType: CVPixelFormatType(rawValue: kCVPixelFormatType_32ARGB),
                    size: CVImageSize(width: Int(size.width), height: Int(size.height))))
            for tenth in 0..<1200 {
                let picture = try pool.makeMutablePixelBuffer()
                picture.withUnsafeBuffer { draw(tenth, size: size, on: $0) }
                try await pictures.append(
                    CVReadOnlyPixelBuffer(picture), with: CMTime(value: Int64(tenth), timescale: 10))
            }
            pictures.finish()
            await writer.finishWriting()
            return try Data(contentsOf: file)
        }

        private static func draw(_ tenth: Int, size: CGSize, on pixels: CVPixelBuffer) {
            CVPixelBufferLockBaseAddress(pixels, [])
            defer { CVPixelBufferUnlockBaseAddress(pixels, []) }
            guard
                let context = CGContext(
                    data: CVPixelBufferGetBaseAddress(pixels), width: Int(size.width), height: Int(size.height),
                    bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(pixels),
                    space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue)
            else { return }
            context.setFillColor(UIColor(red: 0.13, green: 0.39, blue: 0.56, alpha: 1).cgColor)
            context.fill(CGRect(origin: .zero, size: size))
            context.translateBy(x: 0, y: size.height)
            context.scaleBy(x: 1, y: -1)
            UIGraphicsPushContext(context)
            (String(format: "%05.1f", Double(tenth) / 10) as NSString).draw(
                at: CGPoint(x: 90, y: 80),
                withAttributes: [
                    .font: UIFont.monospacedDigitSystemFont(ofSize: 96, weight: .bold),
                    .foregroundColor: UIColor.white,
                ])
            UIGraphicsPopContext()
        }
    }
#endif
