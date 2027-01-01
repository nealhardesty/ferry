# Moving to another phone

*What to do by hand, and why nothing is lost.*

> **Note:** Ferry cannot hand its setup to another phone yet. You set it up again there, which takes a few minutes.

Android's own backup does not copy Ferry's setup either. Passwords and keys never leave this phone.

## On the old phone

1. Open **Syncs** and let each sync finish. Every one should say **Up to date**.
2. Look whether a folder is **Hidden from Other Apps**. Those files are on this phone and in the folder they sync with, nowhere else.
3. Push your git repositories.
4. Make sure you know the password of each vault. A fingerprint on this phone does not help on another one.

## On the new phone

1. Install Ferry, and [let it see your files](help:phone).
2. Add your servers and accounts. For Google Drive, you can use the same project and client ID.
3. Open each vault's folder in Browse, and unlock it with its password.
4. Make your syncs again, with the same two folders.

A first run deletes nothing. If you copied the files to the new phone already, Ferry matches what is the same and copies only the rest. If files are different in the two folders, it asks first.

Do not uninstall Ferry on the old phone until the new one is **Up to date**. Uninstalling deletes its hidden folders.
