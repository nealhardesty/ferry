# Vaults

*Encrypted folders that Cryptomator can open too.*

A vault is a folder whose names and contents are encrypted before they leave this device. It can sit on a NAS, in a bucket, on a WebDAV server or on the device itself, and it works the same way everywhere. Whoever runs the storage sees scrambled names and scrambled contents.

Ferry reads, writes and creates vaults in the Cryptomator format, so the Cryptomator apps on a Mac, a PC or another phone can open the same vault.

> **Caution:** Ferry's vault code is unaudited. Keep a second copy of anything in a vault that Ferry creates or writes to.

## Creating a vault

1. Choose a location for it. An empty folder is best, and it must not already hold a vault.
2. Give it a name. This is only how Ferry lists it.
3. Choose a password and type it twice.
4. Read the notice, and create.

The new vault opens unlocked and appears in Browse beside your other locations.

### The password is the only key

> **Caution:** There is no recovery key in this version, and a vault's password cannot be changed. If the password is forgotten, the contents cannot be read by Ferry, by Cryptomator, or by anyone else.

Choose a long password you will not lose, and keep it somewhere safe, such as a password manager. Length matters more than symbols: four or five unrelated words are stronger than a short tangle of punctuation.

## Adding a vault you already have

Add the folder that holds it as a location. When Ferry sees a vault at the top of a location it offers to add it. The vault is added locked, and nothing is read until you unlock it.

## Unlocking

Tap the vault and type its password. Checking a password takes a moment on purpose: the format makes every guess slow, which is what protects a good password.

Ferry says plainly which of these happened if it cannot unlock:

| What Ferry says | What it means |
|---|---|
| The password is not right | Nothing else is wrong. Try again |
| The vault is damaged | Its key file or its settings file is missing or altered. Restore those two files from your second copy |
| This kind of vault is not supported | It is older than format 8, uses the newer UVF format, or is managed by Cryptomator Hub |
| The storage is not answering | The vault is fine. The server under it cannot be reached right now |

A vault older than format 8 can be brought up to date by opening it once in Cryptomator.

### Face ID

A vault's password can be kept in the iOS Keychain behind Face ID or Touch ID, so that unlocking takes a glance. This is off until you switch it on for a vault, and the password stays on this device only. Turning it off removes the kept password.

## Locking

A vault locks:

- after 10 minutes without use, unless you choose another time for it, or never;
- when the app lock applies;
- when you lock it yourself, or choose Lock All.

Locking drops the keys from memory at once. Anything being read or written stops within a moment, and everything inside answers "locked" until you unlock again.

## What Ferry leaves on the device

Nothing decrypted. Keys exist only in memory while a vault is unlocked. Thumbnails of files in a vault are kept in memory only. Places inside a vault are never listed under Recents, and notifications never name a file from a vault.

Files you copy out of a vault into an ordinary folder are ordinary files, by your choice.

## Removing a vault

Removing a vault makes Ferry forget it, along with any kept password. **The encrypted files are not touched**, and the vault can be added again at any time.

## What unaudited means

Ferry does not use Cryptomator's own code. It has its own implementation of the published vault format, built from maintained cryptography libraries, with no cipher of Ferry's invention.

- It is tested in both directions against Cryptomator's official command-line tool: Ferry reads vaults the tool made, and the tool reads and changes vaults Ferry made.
- It has not been examined by an independent security auditor.
- The official Cryptomator desktop and phone apps have not yet been checked by a person against a vault Ferry wrote.

That is why the advice is to keep a second copy, and why Ferry says so wherever a vault is created.

## Working with Cryptomator

Ferry reads and writes vault format 8, the current one since 2021, with either cipher: AES-GCM, which new vaults use, and AES-CTR with HMAC, which older ones use. New vaults from Ferry use AES-GCM unless you choose otherwise.

## What the format does not hide

These are properties of the vault format, the same in every app that reads it.

- **Sizes and shape.** File sizes, how many files are in each folder, when things changed, and the shape of the folder tree can be read from the encrypted vault. Names and contents cannot.
- **A file cut short.** If whole chunks are removed from the end of an encrypted file, what is left reads as a shorter file. A cut anywhere else, or chunks moved around, is detected.
- **Which content belongs to which name.** Someone who can write to the storage can swap the contents of two encrypted files, or put back an old version of one, without the password.
- **Folder pointers.** Someone who can write to the storage can point one folder at another folder's contents.

A vault keeps what you store private. It does not stop someone who controls the storage from damaging or rearranging it, which is one more reason for the second copy.
