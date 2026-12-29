import FerryCore
import Foundation

/// The vault screens' own words for what can go wrong (SPEC §10.3, §22.4).
/// A wrong password, a damaged vault and a vault of a kind Ferry cannot read
/// are three different things to the person looking at the screen, and each
/// is said in its own words.
enum VaultWords {
    /// What happened and what to do, for an error from a vault call.
    /// `storage`: the name of the location the vault's files are in.
    static func problem(for error: FerryError, storage: String? = nil) -> Problem {
        let code = error.detail().code
        switch (error.kind(), code) {
        case (_, "vault.password.wrong"):
            return Problem(
                "That password does not open this vault.",
                advice: "Check the keyboard and Caps Lock, then try again. Nothing was changed.",
                error: nil)
        case (_, "vault.password.needed"), (_, "vault.password.empty"):
            return Problem("Enter the vault's password.", advice: nil, error: nil)
        case (.corrupt, _):
            return Problem(
                "This vault's key file or settings are damaged.",
                advice:
                    "Ferry will not guess at a damaged vault. Restore masterkey.cryptomator and vault.cryptomator from a backup, or check the vault in Cryptomator.",
                error: error)
        case (.unsupported, "vault.unsupported"):
            return Problem(
                "Ferry cannot open this kind of vault.",
                advice:
                    "Ferry reads Cryptomator vaults of format 8. An older vault is brought up to date by opening it once in Cryptomator. Vaults managed by Cryptomator Hub, and the newer UVF format, are not supported yet.",
                error: error)
        case (.notFound, "vault.not-a-vault"):
            return Problem(
                "There is no vault in that folder.",
                advice:
                    "A vault's folder holds vault.cryptomator and masterkey.cryptomator. Check the folder, or create a new vault there.",
                error: error)
        case (.conflict, "vault.exists"):
            return Problem(
                "There is already a vault in that folder.",
                advice: "Add it as an existing vault, or choose another folder for the new one.",
                error: nil)
        case (.conflict, "vault.already-added"):
            return Problem("That vault is already in Ferry.", advice: nil, error: nil)
        case (.conflict, "vault.in-use"):
            return Problem(
                "A sync still uses this vault.", advice: "Remove it from the sync first.", error: error)
        case (.unreachable, _):
            if let storage {
                return Problem(
                    "The server that holds this vault's encrypted files is not answering.",
                    advice: "Its files are on \(storage). Check the connection, then try again.",
                    error: error)
            }
            return Problem(
                "The server that holds this vault's encrypted files is not answering.",
                advice: "Check the connection, then try again.", error: error)
        case (.auth, _):
            if let storage {
                return Problem(
                    "The account that holds this vault's encrypted files needs you to sign in again.",
                    advice: "Its files are on \(storage). Open that connection and sign in.", error: error)
            }
            return Problem(error)
        case (.locked, _) where code.hasPrefix("app.keychain"), (.permission, _) where code.hasPrefix("app.keychain"):
            return Problem(
                "The kept password could not be read from the Keychain.",
                advice: "Type the password instead.", error: error)
        default:
            return Problem(error)
        }
    }

    /// Lock-after times offered for a vault, in seconds. Zero: never for
    /// idleness (it still locks with the app and by hand).
    static let lockAfterChoices: [UInt32] = [60, 300, 600, 1800, 3600, 0]

    static func lockAfter(_ seconds: UInt32) -> String {
        if seconds == 0 { return String(localized: "Never") }
        return Duration.seconds(Int64(seconds)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide))
    }
}

extension VaultCipher {
    var title: LocalizedStringResource {
        switch self {
        case .aesGcm: "AES-GCM"
        case .aesCtrHmac: "AES-CTR with HMAC"
        }
    }

    var blurb: LocalizedStringResource {
        switch self {
        case .aesGcm: "The standard for new vaults, in Cryptomator and in Ferry."
        case .aesCtrHmac: "What vaults made before 2021 use. Choose it only if an old app must read this vault."
        }
    }
}

extension VaultDetection {
    /// What a folder turned out to hold, for someone adding a vault.
    var problem: Problem? {
        switch self {
        case .cryptomator:
            nil
        case .legacy:
            Problem(
                "This vault is in an older format.",
                advice: "Open it once in Cryptomator, which brings it up to date, then add it here.")
        case .uvf:
            Problem(
                "This vault is in the newer UVF format.",
                advice: "Ferry does not read that format yet.")
        case .notAVault:
            Problem(
                "There is no vault in that folder.",
                advice:
                    "A vault's folder holds vault.cryptomator and masterkey.cryptomator. Check the folder, or create a new vault there."
            )
        }
    }
}

extension VaultStatus {
    /// The vault's state in a word or two, for its row and its screen.
    var stateWords: LocalizedStringResource {
        if !unlocked { return "Locked" }
        return skippingUnreadable ? "Unlocked, skipping damaged files" : "Unlocked"
    }
}
