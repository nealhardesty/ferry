# Vaults

*Encrypted folders that Cryptomator can open too.*

A vault is a folder whose names and contents are encrypted before they leave this device. It can sit on a NAS, in a bucket, on a WebDAV server or on the device itself, and it works the same way everywhere. Whoever runs the server sees only encrypted names and encrypted contents.

Ferry reads, writes and creates vaults in the Cryptomator format, so the Cryptomator apps on a Mac, a PC or another phone can open the same vault.

> **Caution:** Ferry's vault code is unaudited. Keep a second copy of anything in a vault that Ferry creates or writes to.

## Creating a vault

Choose **New Vault** under Locations in Browse, or in Settings under Locations. **New Vault Here…** on a location's own screen starts with that location chosen.

1. Give it a name. This is how Ferry lists it.
2. Choose where its files go: a location, and then either a new folder named for the vault, or the top of the location. The folder must not already hold a vault.
3. Choose a password of at least 8 characters and type it twice. Ferry shows how strong it is as you type.
4. **Create Vault.** The notice above it says what to keep in mind: the password cannot be reset, and a second copy is wise.

Under Options you can unlock with Face ID from the start, give this vault its own time to lock, and choose the cipher. AES-GCM is the standard for new vaults; choose AES-CTR with HMAC only if an old app must read this vault.

The new vault opens unlocked and appears in Browse beside your other locations.

### Where the encrypted files are

When Ferry makes a folder for a new vault it also keeps that folder as a location of its own, named for the vault with "(encrypted files)" after it. Browse and the folder choosers do not list it, because what is in it is encrypted, and a file copied into it by hand could damage the vault. The vault's screen says where its encrypted files are, and Cryptomator opens them there.

**Show Vaults' Encrypted Files**, in Settings under Files and Transfers, lists these locations in Browse after all. Locations in Settings always lists them, because that is where a location is renamed or removed. Removing a location with a vault's encrypted files in it also removes the vault from Ferry: Ferry says so first, and asks once. The encrypted files stay where they are.

### The password is the only key

> **Caution:** There is no recovery key in this version, and a vault's password cannot be changed. If the password is lost, the contents cannot be read by Ferry, by Cryptomator, or by anyone else.

Choose a long password you will not lose, and keep it somewhere safe, such as a password manager. Length matters more than symbols: four or five unrelated words are stronger than a short tangle of punctuation.

## Adding a vault you already have

**The short way: browse to it.** Open the folder that holds the vault, on any location. Ferry recognizes a Cryptomator vault by its files (`vault.cryptomator`, `masterkey.cryptomator` and the folder `d`) and says so at the top of the folder: **This folder is a Cryptomator vault**. Tap **Unlock**, enter its password, and you are looking at what is in it. That one step also adds the vault to Ferry, where it is; nothing is moved or changed, and if the password is wrong nothing is added. From then on the folder is shown as a vault in the list above it.

- A vault of an older format, or one with a file missing, is named as exactly that, and Ferry does not guess at it.
- Ferry learns that a folder is a vault when you open the folder, from the list it has just read. It does not go looking inside every folder.

**The other way.** In Settings, under Vaults or Locations, choose **Add Existing Vault** and the location whose top folder holds the vault. When Ferry sees a vault at the top of a location you have just added, it offers to add it there and then.

The vault is added locked. Nothing is read but those two files until you unlock it.

## Unlocking

Tap the vault and type its password. Checking a password takes a moment on purpose: the format makes every guess slow, which is what protects a good password.

Ferry says plainly which of these happened if it cannot unlock:

| What Ferry says | What it means |
|---|---|
| That password does not open this vault | Nothing else is wrong. Try again |
| This vault's key file or settings are damaged | Its key file or its settings file is missing or altered. Restore those two files from your second copy |
| Ferry cannot open this kind of vault | It is older than format 8, uses the newer UVF format, or is managed by Cryptomator Hub |
| The server that holds this vault's encrypted files is not answering | The vault is fine. Its server cannot be reached right now |

A vault older than format 8 can be brought up to date by opening it once in Cryptomator.

### Face ID

A vault's password can be kept in the iOS Keychain behind Face ID or Touch ID, so that unlocking takes a glance. This is off until you switch it on for a vault, and the password stays on this device only. Turning it off removes the kept password.

## Working inside a vault

An unlocked vault is a location like any other. Files are copied and moved in and out, made, renamed, edited and deleted, and each is encrypted as it is written. A file appears under its name in the vault only when it is whole, so a transfer that is cut off leaves no half-written file behind.

A vault, or a folder inside one, can be one of a sync's folders. Such a sync waits while the vault is locked and says so, with Unlock beside it, and runs once the vault is open.

## Locking

A vault locks:

- after 10 minutes without use, unless you choose another time for it, or never;
- when App Lock applies;
- when you lock it yourself, or choose **Lock All Vaults**.

Locking drops the keys from memory at once. Anything being read or written stops within a moment, and everything inside answers "locked" until you unlock again.

## What Ferry leaves on the device

Nothing decrypted. Keys exist only in memory while a vault is unlocked. Thumbnails of files in a vault are kept in memory only. Folders and files inside a vault are never listed under Recents, and notifications never name a file from a vault.

Files you copy out of a vault into an ordinary folder are ordinary files, by your choice.

## Files that cannot be read

Two different things can go wrong among a vault's encrypted files, and Ferry treats them differently.

**A file that was cut short.** If another program was interrupted while writing an encrypted file, the file's name can still be read and its contents cannot. Ferry lists it with a warning triangle and the word Damaged. It cannot be opened or copied. It can be renamed, deleted, or replaced with a good copy. A sync leaves it alone and reports it. The rest of the folder is listed as usual.

**A file whose name cannot be read.** This is usually a conflict copy that a sync service such as a cloud drive's own app left among the vault's encrypted files. Ferry refuses to list a folder that holds one, and says the file is damaged. It does not quietly hide the file, because a file missing from a list looks deleted, and a sync would then delete the other copy.

### Skipping damaged files

A vault can be unlocked so that files which cannot be read are hidden and the rest of the folder is listed. It is a way to look through a littered vault and rescue what is in it.

- **No sync runs through a vault unlocked this way.** A sync with a folder in it waits, and says **Waiting for a vault to be unlocked without skipping**. Nothing is changed while it waits.
- The vault is shown as **Unlocked, skipping damaged files**. Its screen offers **Unlock Without Skipping…**, and a waiting sync's screen offers the same. After that the syncs run by themselves.
- **Nothing is deleted permanently through it either.** While the vault is open this way, Ferry will not resolve a conflict of such a sync, empty its trash, remove the sync together with its trash, or remove the copies of something you choose not to sync. Each of these deletes on the strength of a listing, and a listing that hides files cannot be trusted for that. The buttons are switched off and say why. Putting a file back from trash, and Don't Sync This with **Keep the Copies**, still work.
- If the vault really does hold a file that cannot be read, a sync through that folder then fails and says so. Remove the stray files with Cryptomator's own tools.

> **Note:** This build of the app always unlocks a vault the usual way and has no switch for skipping. The command-line tool reads a vault this way with `ferry ls`, `ferry cat` and `ferry get --skip-unreadable`.

## Removing a vault

**Remove Vault from Ferry…** takes the vault out of Ferry, along with any kept password. **The encrypted files are not touched**, and the vault can be added again at any time, with its password.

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
- **Which content belongs to which name.** Someone who can write to the server can swap the contents of two encrypted files, or put back an old version of one, without the password.
- **Folder pointers.** Someone who can write to the server can point one folder at another folder's contents.

A vault keeps what you store private. It does not stop someone who controls the server from damaging or rearranging it, which is one more reason for the second copy.
