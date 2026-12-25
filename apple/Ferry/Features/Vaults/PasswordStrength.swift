import Foundation

/// A rough measure of how hard a password is to guess, to guide someone
/// choosing one for a new vault (SPEC §10.6).
///
/// It is a guide and says so: it counts length and variety and takes points
/// off for the patterns people reach for. It never sends the password
/// anywhere and keeps nothing.
struct PasswordStrength: Equatable, Sendable {
    enum Level: Int, Comparable, Sendable, CaseIterable {
        case empty
        case tooShort
        case weak
        case fair
        case good
        case strong

        static func < (lhs: Level, rhs: Level) -> Bool { lhs.rawValue < rhs.rawValue }
    }

    /// The fewest characters a vault password may have.
    static let minimumLength = 8

    let level: Level
    /// The estimate behind the level, in bits.
    let bits: Double

    /// Whether a vault may be created with it.
    var isAcceptable: Bool { level >= .weak }

    /// How many of the meter's four segments are filled.
    var filled: Int {
        switch level {
        case .empty, .tooShort: 0
        case .weak: 1
        case .fair: 2
        case .good: 3
        case .strong: 4
        }
    }

    var title: LocalizedStringResource {
        switch level {
        case .empty: "Choose a password"
        case .tooShort: "Too short"
        case .weak: "Weak"
        case .fair: "Fair"
        case .good: "Good"
        case .strong: "Strong"
        }
    }

    var advice: LocalizedStringResource {
        switch level {
        case .empty:
            "Four or more unrelated words make a password that is strong and easy to type."
        case .tooShort:
            "Use at least 8 characters. Longer is better than complicated."
        case .weak:
            "This could be guessed. Make it longer: a few unrelated words work well."
        case .fair:
            "This would hold up for a while. One or two more words would make it strong."
        case .good:
            "A good password. Make sure you can remember it: there is no way to reset it."
        case .strong:
            "A strong password. Make sure you can remember it: there is no way to reset it."
        }
    }

    static func assess(_ password: String) -> PasswordStrength {
        if password.isEmpty { return PasswordStrength(level: .empty, bits: 0) }
        let characters = Array(password)
        if characters.count < minimumLength { return PasswordStrength(level: .tooShort, bits: 0) }

        var pool = 0.0
        if characters.contains(where: { $0.isLowercase }) { pool += 26 }
        if characters.contains(where: { $0.isUppercase }) { pool += 26 }
        if characters.contains(where: { $0.isNumber }) { pool += 10 }
        if characters.contains(where: { $0 == " " }) { pool += 1 }
        if characters.contains(where: { ($0.isPunctuation || $0.isSymbol) && $0.isASCII }) { pool += 32 }
        if characters.contains(where: { !$0.isASCII }) { pool += 64 }
        var bits = Double(characters.count) * log2(max(pool, 2))

        // What people reach for is what a guesser tries first.
        let lowered = password.lowercased()
        let distinct = Set(lowered).count
        if distinct <= 2 {
            bits *= 0.15
        } else if distinct <= 4 {
            bits *= 0.5
        }
        if common.contains(where: { lowered.contains($0) }) { bits *= 0.45 }
        let steps = runsOfNeighbours(in: lowered)
        if steps * 2 >= characters.count { bits *= 0.4 }
        // Dictionary words are worth far less than their letters, but several
        // unrelated ones add up: count a word as about 11 bits.
        let words = lowered.split(whereSeparator: { !$0.isLetter }).filter { $0.count >= 3 }
        let letters = characters.filter(\.isLetter).count
        if words.count >= 2, letters * 10 >= characters.count * 8 {
            bits = min(bits, Double(words.count) * 11 + Double(characters.count - letters) * 4 + 16)
        }

        let level: Level =
            switch bits {
            case ..<40: .weak
            case ..<56: .fair
            case ..<72: .good
            default: .strong
            }
        return PasswordStrength(level: level, bits: bits)
    }

    /// How many characters continue a run such as `abcd`, `4321` or `qwerty`.
    private static func runsOfNeighbours(in text: String) -> Int {
        let scalars = Array(text.unicodeScalars.map(\.value))
        guard scalars.count > 2 else { return 0 }
        var count = 0
        for index in 1..<scalars.count {
            let difference = Int(scalars[index]) - Int(scalars[index - 1])
            if abs(difference) <= 1 { count += 1 }
        }
        for row in ["qwertyuiop", "asdfghjkl", "zxcvbnm"] {
            for start in row.indices {
                let end = row.index(start, offsetBy: 4, limitedBy: row.endIndex) ?? row.endIndex
                let piece = row[start..<end]
                if piece.count == 4, text.contains(piece) { count += 4 }
            }
        }
        return count
    }

    private static let common = [
        "password", "passwort", "letmein", "welcome", "iloveyou", "dragon", "monkey", "football",
        "sunshine", "princess", "admin", "login", "secret", "cryptomator", "ferry", "vault",
    ]
}
