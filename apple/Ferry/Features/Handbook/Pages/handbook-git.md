# Git

*Repositories, one Sync button, and what happens when both have changed.*

A repository is a location like any other: a folder on this device that Browse, the editor and other apps can all use. Ferry adds a branch, a Sync button and a history to it.

## Add a repository

1. In Browse, tap Add Location, then Git Repository.
2. Tap one of your repositories on GitHub. Or type an address that starts with `https`, with a user name and a token if it asks for them.
3. Ferry clones it and opens it.

It goes into a folder called Repositories, which the Files app shows under Ferry. Under Options you can keep it in another location on this device.

**Recent History Only** copies the latest commits and not the rest, which is quicker for a large repository. The files are all there. Get Older Commits, at the end of History, copies the rest later.

A repository that is already on this device, cloned by another app, is added from its folder: open the folder in Browse and tap Add.

SSH addresses do not work in Ferry. Every host that offers one also offers an `https` address.

## Sign in

Settings › Git and GitHub has the GitHub account. You can sign in with a token made on GitHub. Where Ferry offers a code, type it on GitHub's page and you are signed in.

Any other host takes a user name and a token when you add the repository. Tokens are kept in this device's Keychain and nowhere else.

## The Sync button

Every folder of a repository shows its branch at the top, and Sync beside it. One tap does all of this:

1. Gets what is new from the server.
2. Commits what you changed, with a message such as "Update from iPhone: 3 files". You can change the message in Settings.
3. Puts your commits after the new ones.
4. Pushes.

**Nothing is ever force-pushed.** Files that the repository's `.gitignore` names are not committed.

## Changes, history and branches

Tap the branch to open the repository.

- **Changes** lists what is different from the last commit. Tap a file to see its lines. Write a message and commit everything, or stage only some files first.
- **Discard** puts a file back as the last commit has it. Ferry keeps the discarded version for a while: Recently Discarded, under Changes, puts it back.
- **History** lists the commits, and which of them are not pushed yet.
- **Branches** switches to another branch, or makes a new one.

In Browse, a status icon shows which files are new, changed or in conflict.

## When both have changed

If you and somebody else changed the same lines, Ferry undoes its attempt and pushes nothing. Your commits are safe on this device. The repository needs attention, and offers one way on:

1. Push your work to a new branch. Ferry suggests a name.
2. On GitHub, open a pull request from it. There the two can be brought together.

## Sync automatically

Repository Settings has a switch, off to start with. It does what the button does, after you change files or at set times. If both have changed the same lines it pushes nothing, and tells you.

## Pull requests

For a repository on GitHub you can read pull requests, with their comments, checks and changed files, and open a new one. Open in GitHub leads to the page where you review and merge.

## If something is unfinished

Another tool may have started a merge or a rebase and not finished it. Ferry says so and turns Sync off. Finish it in that tool. Until then the files can still be opened.
