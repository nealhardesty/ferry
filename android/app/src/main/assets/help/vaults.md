# Vaults

*Encrypted folders that Cryptomator can open too.*

A vault is a folder whose names and contents are encrypted before they leave this phone. It can be on the phone, on a NAS, in a bucket or on a WebDAV server, and works the same everywhere. Whoever runs the server sees only encrypted names and contents.

Ferry uses the Cryptomator format, so the Cryptomator apps on a computer or another phone can open the same vault.

> **Caution:** Ferry's vault code has not been examined by an independent security auditor. Keep a second copy of anything in a vault that Ferry makes or writes to.

## Making a vault

Choose **New Vault** in Add Location. [Open New Vault](ferry:new-vault)

1. Give it a name.
2. **Encrypted Files Go In** says where its files are kept. Tap it to choose another folder.
3. Choose a password of at least 8 characters, and type it twice.
4. Choose **Create Vault**.

It opens at once, and is listed in Browse.

> **Caution:** The password is the only key. Ferry cannot reset or change it. If you lose the password, nobody can read what is in the vault.

A long password is a good one: four or five words that have nothing to do with each other. Keep it in a password manager.

## Opening a vault you have

Open its folder in Browse, wherever it is. Ferry sees what it is and says **This folder is a Cryptomator vault**. Choose **Unlock** and type its password. Nothing is moved. From then on the vault is listed in Browse.

If Ferry cannot open it, it says why:

| Ferry says | What to do |
|---|---|
| **That password does not open this vault.** | Nothing else is wrong. Try again |
| **This is a Cryptomator vault of an older format** | Open it once in Cryptomator, which brings it up to date |
| **This is a Cryptomator vault with a part missing** | Bring the missing file back from your second copy |
| **This vault’s own files are damaged.** | Bring back `masterkey.cryptomator` and `vault.cryptomator` from your second copy |

## A fingerprint or your face

**Keep the Password on This Phone** keeps it encrypted, and your fingerprint or face then opens the vault. It is off until you switch it on, for each vault. Switch it off in the vault's settings, and the kept password is removed.

## Working in a vault

An open vault is a location like any other. Files are encrypted as they are written.

Files you copy out of a vault are ordinary files again.

### Syncing a vault

A vault, or a folder in it, can be one of a sync's folders. While the vault is locked the sync waits, and says so.

To let it run at night, switch on **Keep the Password on This Phone**, then **Use It for Syncs While Ferry Is Closed**. Ferry then opens the vault for the sync by itself.

## Locking

A vault locks after 10 minutes without use, when [App Lock](help:app-lock) applies, and when you lock it: choose **Lock** in its menu in Browse.

- **Lock Vaults After**, in Settings under **App Lock and Vaults**, sets the time for all of them.
- **Vault Settings**, in a vault's menu, sets it for one.
- **Lock All Vaults Now** locks every vault.

Locking removes the keys from memory at once. A file that was open is closed.

## What Ferry leaves on the phone

Once a vault is locked, nothing of it that can be read. Keys and small pictures of its files are kept in memory only. While the vault is open, Ferry may need a readable copy of a file to show it. That copy is in Ferry's own storage, where no other app can look, and is deleted when the vault locks.

Nothing in a vault is listed in Recents, and no notification names a file.

If you share a file from a vault, the other app gets it readable. Share only to apps you trust.

## Files that cannot be read

- *A file that says Damaged* was cut short while another program wrote it. It cannot be opened or copied. Rename it, delete it, or put a good copy in its place. A sync leaves it alone.
- *A folder that will not open* has an encrypted file whose name cannot be read, usually a second version that another sync service made. Ferry does not hide it, because a hidden file looks deleted. Remove the stray file with Cryptomator.

## Removing a vault

**Remove Location…**, in the vault's menu, takes it out of Ferry, and removes a kept password. The encrypted files stay where they are. You can open the vault again at any time with its password.

## What the format does not hide

This is the same in every app that uses it.

- Someone with the encrypted files can see how large they are, how many there are, and when they changed. Names and contents they cannot see.
- Someone who can write to the server can damage files, swap them, or put an old version back. That is one more reason for a second copy.
