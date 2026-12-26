import Foundation

/// The name of Ferry's own Documents folder as a location (SPEC §19.6):
/// what the Files app calls the same place on this kind of device.
///
/// The name is stored with the location, so it travels: a database that
/// was made on an iPhone and restored to an iPad still says "On My
/// iPhone". `corrected` is how that is put right at launch.
enum DeviceFolderName {
    static let phone = "On My iPhone"
    static let pad = "On My iPad"

    /// Whether this is an iPad, asked of the hardware and not of UIKit,
    /// so that it can be read from any thread: the stand-in core and the
    /// handbook are made off the main one.
    static let isPad: Bool = {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] {
            return simulated.hasPrefix("iPad")
        }
        var info = utsname()
        uname(&info)
        let machine = withUnsafeBytes(of: &info.machine) { bytes in
            String(decoding: bytes.prefix(while: { $0 != 0 }), as: UTF8.self)
        }
        return machine.hasPrefix("iPad")
    }()

    static var current: String { name(pad: isPad) }

    static func name(pad isPad: Bool) -> String {
        isPad ? String(localized: "On My iPad") : String(localized: "On My iPhone")
    }

    /// The right name for a stored one that is the other kind of device's.
    /// `nil` when there is nothing to put right: the name is already this
    /// device's, or it is one the person chose.
    static func corrected(_ stored: String, pad isPad: Bool) -> String? {
        let other = isPad ? phone : pad
        return stored == other ? name(pad: isPad) : nil
    }

    /// A text that names the folder, for this kind of device: the handbook
    /// and the notes under a choice are written with the iPhone's name.
    static func fitted(_ text: String, pad isPad: Bool) -> String {
        isPad ? text.replacingOccurrences(of: phone, with: pad) : text
    }
}
