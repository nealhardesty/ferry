# Git

*Repositories, one Sync button, and what happens when both have changed.*

A repository is a folder on this phone that Browse and other apps can all use. Ferry adds a branch, a Sync button and a history to it.

## Adding a repository

Choose **Git Repository** in Add Location. [Add a repository](ferry:add-repository)

- Signed in to GitHub, tap one of your repositories.
- For any other server, type its address, with a user name and a token if it asks for them. Then choose **Clone**.

You can leave Ferry while it clones. A notification shows that it goes on.

Repositories go to `Ferry/Repositories` on this phone. Under **Options**, **Keep it in** chooses another folder. **Recent history only** copies the latest commits, which is quicker for a large repository. **Get Older Commits**, at the end of its history, brings the rest later.

A repository that is on this phone already: open its folder in Browse, and choose **Add**.

Addresses that start with `ssh` or `git@` do not work in Ferry. Use the one that starts with `https`.

## Signing in

**Git and GitHub**, in Settings, has your GitHub account and your name for commits. [Open Git and GitHub](ferry:git)

Sign in with a token you make on GitHub: **Make a Token on GitHub** opens the right page. Where Ferry offers **Sign In with a Code**, type that code on GitHub's page instead.

Tokens are encrypted on this phone, and sent only to the server they are for.

A server at home may have a certificate it made for itself. Ferry then shows its fingerprint. Compare it with the one the server shows, and choose **Trust This Certificate** only if they match.

## The Sync button

Every folder of a repository shows its branch at the top, with **Sync** beside it. One tap does all of this:

1. Gets what is new from the server.
2. Commits what you changed.
3. Puts your commits after the new ones.
4. Pushes.

Nothing is ever force-pushed. What the repository's `.gitignore` names is not committed.

## Changes, history and branches

Tap the branch to open the repository.

- **Changes** lists what is different from the last commit. Tap a file to see its lines. Choose **Commit All**, or stage some files first and choose **Commit Staged**.
- **Discard…** puts a file back as the last commit has it. Ferry keeps your version for a while: **Recently Discarded** brings it back. Hold a file in the list to discard only that one.
- **History** lists the commits, and which are not pushed yet.
- **Branches** switches to another branch, or makes a new one.
- **Pull Requests**, for a repository on GitHub, lists them with their comments, checks and files, and opens a new one. You review and merge on GitHub.

## When both have changed

If you and somebody else changed the same files, Ferry pushes nothing. Your commits are safe on this phone. The repository says it needs attention: choose **See What to Do**, then **Push to a New Branch**. On GitHub, open a pull request from it, and bring the two together there.

## Syncing by itself

**Repository Settings** has **Sync automatically**, off at first. It does what the button does: after changes, every 15 minutes, every hour, or every day. If both have changed the same files it pushes nothing and tells you.

## Good to know

- Another tool may have started a merge or a rebase and not finished it. Ferry says so, and only opens the folder until you finish it there.
- The phone's storage knows no links between files. Git keeps a link as a small text file here. On the server it stays a link.
- **Remove from Ferry…** takes a repository out of the list. No file is touched.
