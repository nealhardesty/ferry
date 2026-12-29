# Handoff: git-app

Git and GitHub in the iPhone and iPad app (ROADMAP phase 5, SPEC §11). Started 2026-12-28.

## The screens, decided before building

| Screen | Reached by | Holds |
|---|---|---|
| Add a repository | Add Location › Git Repository | Your GitHub repositories (search; one tap clones), or an address with user name and token. Options: where it goes (`Repositories` in Ferry's own folder), recent history only. Progress with Cancel, then the repository opens in Browse |
| A folder in a repository | Browse | A bar under the path: the branch and how things stand (opens Repository), and the one Sync button. Status icons for changed, new and conflicted files where sync's are |
| Repository | The bar; a sheet with its own stack, the same on iPhone and iPad | Sync, what needs attention, Changes, History, Branches, Pull Requests (GitHub only), its settings |
| Changes | Repository | Message and Commit at the top; staged and not staged; a tap on a file shows its changes; Discard asks once. With nothing staged the button is Commit All |
| A file's changes | Changes, a commit, a pull request | Wrapped lines with numbers and + or − signs, never color alone |
| History, a commit | Repository | Paged; commits not pushed yet are marked |
| Branches | Repository | Switch by a tap; New Branch makes one and switches to it |
| Both changed | A sync that conflicts | The files, and one button: push to a new branch, then the pull request form already filled in (GitHub), or the push alone |
| Pull requests | Repository | Open and closed; one with description, comments, checks, files; New; Open in GitHub |
| Git and GitHub | Settings | The account (code or token), author name and email, commit message |

Success is said in the bar for a few seconds. The only confirmations are Discard and Remove.

## What the app needs from the core

A wish, for `git-core` to shape as it likes; the app maps it in one file, `LiveCore+Git.swift`.

1. **Repository**: id, location id (a clone makes a location), name, remote address, web address
   and owner/name on GitHub, branch or detached, ahead, behind, counts of changed and conflicted
   files, state (ok, or left half-finished by another tool), why it needs attention, auto-sync,
   shallow, last sync and its result, identity and message of its own. List, get, and "which
   repository holds this location and path, and the path inside it": the same folder is reached
   through Ferry's own folder too.
2. **Clone**: address, folder name, parent location and path, shallow, credentials (GitHub
   account; user name and token; none). A handle with `cancel` and `wait`; progress events. A
   clone that fails or is canceled leaves no folder and no location.
3. **Status** by file, staged and unstaged apart; stage, unstage, discard, commit.
4. **Diffs** as hunks of lines with both numbers, and binary / too large: unstaged, staged, a
   commit's file, a pull request's file. **History** paged, with pushed or not.
5. **Branches**: list, create and switch, switch (a code of its own when changes are in the way).
6. **Sync**: a handle, and the outcome as an enum: nothing to do; done with counts; conflict with
   the files; needs sign-in; unusual state. Push to a new branch.
7. **Per repository**: auto-sync, identity, message, new credentials; removing keeps the files.
8. **GitHub**: is there a client ID; device sign-in (code, address, expiry, wait, cancel); token
   sign-in; account; sign out; repositories with search and pages; pull requests: list, one, create.
9. **Events**: repository changed (id). **Notices** for attention, with the repository's id and name.

Please commit the compiled types early, even over bodies that are not written.

## To git-core: one thing that breaks the Apple build (2026-12-28)

`repo_create_branch(…, switch: bool)`: `switch` is a C keyword, and the generated `FerryCoreFFI.h` does
not compile with it. Rename it to `switch_to`. The app calls `repoCreateBranch(id:name:from:switchTo:)`.
