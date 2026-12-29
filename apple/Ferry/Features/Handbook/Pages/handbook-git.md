# Git

*One Sync button, and what happens when two histories are different.*

> **Note:** Not available yet. This page describes how it will work.

A repository is a location like any other: a working copy in Ferry's folder that Browse, the editor and other apps can all use.

## The Sync button

A repository has one button, on purpose the same gesture as syncing a folder.

1. Fetch from the remote.
2. If files changed, stage everything not ignored and commit, with a message such as "Update from iPhone: 3 files".
3. If only the remote has new commits, move forward to them.
4. If you and the remote both have new commits, replay yours on top of the remote's.
5. Push.

**Nothing is ever force-pushed.**

## When there is a conflict

If step 4 cannot be done cleanly, Ferry undoes it and offers one safe way out: push your work to a new branch and open a pull request. Your commits are safe, the main branch is untouched, and the merge can be resolved wherever you prefer.

During an automatic sync a conflict pushes nothing. The repository is shown as needing attention.

## What else is there

- Clone, with a shallow option for large repositories.
- Create and switch branches; view history and changes.
- HTTPS remotes on any host that takes a name and a token.
- On GitHub: sign in with a code, list and clone your repositories, read pull requests and open new ones.

Reviewing and merging stay in GitHub's own app or the browser, one tap away.
