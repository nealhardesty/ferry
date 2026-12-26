import CommonCrypto
import Foundation

/// scrypt (RFC 7914), written from the RFC, for one purpose: the salted hash
/// of the Ferry PIN (SPEC §14.3).
///
/// The system has no scrypt, and the PIN must not wait for the core to be
/// running: the lock screen is up before anything else. So the app carries
/// these hundred lines. They are checked against the RFC's own test vectors
/// (`AppLockTests`). PBKDF2 with HMAC-SHA-256 is the system's.
enum Scrypt {
    /// How hard the hash is to compute.
    struct Cost: Equatable, Sendable, Codable {
        /// The CPU and memory cost, a power of two.
        var n: Int
        /// The block size.
        var r: Int
        /// The parallelisation.
        var p: Int

        /// 16 MiB of memory and some tens of milliseconds on a phone. A PIN
        /// is short, so the hash is not what protects it from someone who
        /// holds the record: the Keychain is. The cost keeps a copied record
        /// from being searched in an instant.
        static let pin = Cost(n: 1 << 14, r: 8, p: 1)

        var isValid: Bool {
            n > 1 && n & (n - 1) == 0 && r > 0 && p > 0 && r * p < (1 << 30) && n <= (1 << 20)
        }
    }

    /// Derives `length` bytes from a password and a salt. `nil` when the
    /// cost is not valid.
    static func derive(password: Data, salt: Data, cost: Cost, length: Int) -> Data? {
        guard cost.isValid, length > 0 else { return nil }
        let blockBytes = 128 * cost.r
        guard var blocks = pbkdf2(password: password, salt: salt, length: cost.p * blockBytes) else { return nil }

        let words = blockBytes / 4
        let v = UnsafeMutablePointer<UInt32>.allocate(capacity: cost.n * words)
        let x = UnsafeMutablePointer<UInt32>.allocate(capacity: words)
        let scratch = UnsafeMutablePointer<UInt32>.allocate(capacity: words)
        defer {
            // The working memory holds what the PIN was stretched into.
            v.update(repeating: 0, count: cost.n * words)
            x.update(repeating: 0, count: words)
            scratch.update(repeating: 0, count: words)
            v.deallocate()
            x.deallocate()
            scratch.deallocate()
        }

        blocks.withUnsafeMutableBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return }
            for i in 0..<cost.p {
                let block = base + i * blockBytes
                for w in 0..<words { x[w] = littleEndian(block + 4 * w) }
                roMix(x: x, v: v, scratch: scratch, n: cost.n, r: cost.r)
                for w in 0..<words { store(x[w], at: block + 4 * w) }
            }
        }
        return pbkdf2(password: password, salt: blocks, length: length)
    }

    // MARK: The pieces of RFC 7914

    /// §5: the memory-hard part.
    private static func roMix(
        x: UnsafeMutablePointer<UInt32>, v: UnsafeMutablePointer<UInt32>, scratch: UnsafeMutablePointer<UInt32>,
        n: Int, r: Int
    ) {
        let words = 32 * r
        for i in 0..<n {
            (v + i * words).update(from: x, count: words)
            blockMix(x: x, scratch: scratch, r: r)
        }
        for _ in 0..<n {
            // Integerify: the first word of the last 64-byte block, modulo n.
            let j = Int(x[(2 * r - 1) * 16]) & (n - 1)
            let vj = v + j * words
            for w in 0..<words { x[w] ^= vj[w] }
            blockMix(x: x, scratch: scratch, r: r)
        }
    }

    /// §4: Salsa20/8 over the 2r blocks, chained, with the results shuffled.
    private static func blockMix(x: UnsafeMutablePointer<UInt32>, scratch: UnsafeMutablePointer<UInt32>, r: Int) {
        var t = (
            UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0),
            UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0), UInt32(0)
        )
        withUnsafeMutableBytes(of: &t) { raw in
            guard let carry = raw.bindMemory(to: UInt32.self).baseAddress else { return }
            carry.update(from: x + (2 * r - 1) * 16, count: 16)
            for i in 0..<(2 * r) {
                let block = x + i * 16
                for w in 0..<16 { carry[w] ^= block[w] }
                salsa208(carry)
                // Even blocks first, then the odd ones.
                let place = scratch + ((i / 2) + (i % 2) * r) * 16
                place.update(from: carry, count: 16)
            }
        }
        x.update(from: scratch, count: 32 * r)
    }

    /// §3: the Salsa20 core with eight rounds.
    @inline(__always)
    private static func salsa208(_ b: UnsafeMutablePointer<UInt32>) {
        var x0 = b[0]
        var x1 = b[1]
        var x2 = b[2]
        var x3 = b[3]
        var x4 = b[4]
        var x5 = b[5]
        var x6 = b[6]
        var x7 = b[7]
        var x8 = b[8]
        var x9 = b[9]
        var x10 = b[10]
        var x11 = b[11]
        var x12 = b[12]
        var x13 = b[13]
        var x14 = b[14]
        var x15 = b[15]
        for _ in 0..<4 {
            x4 ^= rotl(x0 &+ x12, 7)
            x8 ^= rotl(x4 &+ x0, 9)
            x12 ^= rotl(x8 &+ x4, 13)
            x0 ^= rotl(x12 &+ x8, 18)
            x9 ^= rotl(x5 &+ x1, 7)
            x13 ^= rotl(x9 &+ x5, 9)
            x1 ^= rotl(x13 &+ x9, 13)
            x5 ^= rotl(x1 &+ x13, 18)
            x14 ^= rotl(x10 &+ x6, 7)
            x2 ^= rotl(x14 &+ x10, 9)
            x6 ^= rotl(x2 &+ x14, 13)
            x10 ^= rotl(x6 &+ x2, 18)
            x3 ^= rotl(x15 &+ x11, 7)
            x7 ^= rotl(x3 &+ x15, 9)
            x11 ^= rotl(x7 &+ x3, 13)
            x15 ^= rotl(x11 &+ x7, 18)
            x1 ^= rotl(x0 &+ x3, 7)
            x2 ^= rotl(x1 &+ x0, 9)
            x3 ^= rotl(x2 &+ x1, 13)
            x0 ^= rotl(x3 &+ x2, 18)
            x6 ^= rotl(x5 &+ x4, 7)
            x7 ^= rotl(x6 &+ x5, 9)
            x4 ^= rotl(x7 &+ x6, 13)
            x5 ^= rotl(x4 &+ x7, 18)
            x11 ^= rotl(x10 &+ x9, 7)
            x8 ^= rotl(x11 &+ x10, 9)
            x9 ^= rotl(x8 &+ x11, 13)
            x10 ^= rotl(x9 &+ x8, 18)
            x12 ^= rotl(x15 &+ x14, 7)
            x13 ^= rotl(x12 &+ x15, 9)
            x14 ^= rotl(x13 &+ x12, 13)
            x15 ^= rotl(x14 &+ x13, 18)
        }
        b[0] &+= x0
        b[1] &+= x1
        b[2] &+= x2
        b[3] &+= x3
        b[4] &+= x4
        b[5] &+= x5
        b[6] &+= x6
        b[7] &+= x7
        b[8] &+= x8
        b[9] &+= x9
        b[10] &+= x10
        b[11] &+= x11
        b[12] &+= x12
        b[13] &+= x13
        b[14] &+= x14
        b[15] &+= x15
    }

    @inline(__always)
    private static func rotl(_ value: UInt32, _ by: UInt32) -> UInt32 {
        (value << by) | (value >> (32 - by))
    }

    @inline(__always)
    private static func littleEndian(_ bytes: UnsafePointer<UInt8>) -> UInt32 {
        UInt32(bytes[0]) | UInt32(bytes[1]) << 8 | UInt32(bytes[2]) << 16 | UInt32(bytes[3]) << 24
    }

    @inline(__always)
    private static func store(_ value: UInt32, at bytes: UnsafeMutablePointer<UInt8>) {
        bytes[0] = UInt8(truncatingIfNeeded: value)
        bytes[1] = UInt8(truncatingIfNeeded: value >> 8)
        bytes[2] = UInt8(truncatingIfNeeded: value >> 16)
        bytes[3] = UInt8(truncatingIfNeeded: value >> 24)
    }

    /// PBKDF2 with HMAC-SHA-256 and one round, as scrypt uses it.
    private static func pbkdf2(password: Data, salt: Data, length: Int) -> Data? {
        var out = Data(count: length)
        let status = out.withUnsafeMutableBytes { outRaw -> Int32 in
            password.withUnsafeBytes { passwordRaw -> Int32 in
                salt.withUnsafeBytes { saltRaw -> Int32 in
                    CCKeyDerivationPBKDF(
                        CCPBKDFAlgorithm(kCCPBKDF2),
                        passwordRaw.bindMemory(to: CChar.self).baseAddress, password.count,
                        saltRaw.bindMemory(to: UInt8.self).baseAddress, salt.count,
                        CCPseudoRandomAlgorithm(kCCPRFHmacAlgSHA256), 1,
                        outRaw.bindMemory(to: UInt8.self).baseAddress, length)
                }
            }
        }
        return status == kCCSuccess ? out : nil
    }
}
