import FerryCore
import Foundation

/// The words for what can go wrong with a repository and with GitHub
/// (SPEC §22.4), by the core's codes. `headline` and `advice` ask here
/// first; `nil` leaves it to the general words.
extension FerryError {
    var gitWords: (headline: LocalizedStringResource, advice: LocalizedStringResource)? {
        let code = detail().code
        guard code.hasPrefix("git.") || code.hasPrefix("github.") else { return nil }
        switch code {
        case "git.auth":
            return (
                "The server did not accept the sign-in.",
                "Check the user name and token, or sign in again."
            )
        case "git.busy":
            return (
                "Another app is using this repository.",
                "Try again in a moment."
            )
        case "git.remote.missing":
            return (
                "This repository has no address to sync with.",
                "Commits stay on this device."
            )
        case "git.remote.other":
            return (
                "This branch belongs to another server than the one Ferry syncs with.",
                "Switch to another branch."
            )
        case "git.remote.emptied":
            return (
                "The server no longer has any branch of this repository.",
                "Nothing was sent back, in case the history was removed on purpose. Your files and commits are still here."
            )
        case "git.names.same":
            return (
                "Two names in this repository differ only in upper and lower case.",
                "This device can keep only one of them. Change one on a computer."
            )
        case "git.remote.ssh":
            return (
                "Ferry cannot use an SSH address.",
                "Use the address that starts with https."
            )
        case "git.remote.invalid":
            return (
                "That address cannot be used.",
                "Use one that starts with https, with no user name in it."
            )
        case "git.remote.not-found", "github.not-found":
            return (
                "There is no such repository, or your sign-in may not see it.",
                "Check the address. A private repository also looks missing until you sign in."
            )
        case "git.remote.refused":
            return (
                "The server refused the request.",
                "Check what your account may do in this repository."
            )
        case GitCode.rewritten:
            return (
                "The history on the server was replaced.",
                "Put your work on a new branch. Nothing was lost."
            )
        case "git.remote.odd-answer":
            return (
                "That address did not answer like a git server.",
                "Check that it is the address for cloning."
            )
        case "git.redirect":
            return (
                "The server sent Ferry to a different one.",
                "Use that server’s address instead."
            )
        case "git.clone.exists":
            return (
                "Something with that name is already there.",
                "Choose another location under Options, or rename the folder that is there."
            )
        case "git.clone.name":
            return (
                "A folder cannot have that name.",
                "The folder is named after the end of the address. Check the address."
            )
        case "git.place":
            return (
                "A repository must be in a folder on this device.",
                "Choose another location under Options."
            )
        case "git.repo.exists":
            return (
                "Ferry already has this repository.",
                "It is in Browse, under Locations."
            )
        case "git.repo.missing":
            return (
                "The repository’s folder is not there.",
                "Put it back, or remove the repository from Ferry and clone it again."
            )
        case "git.open.not-a-repository":
            return (
                "This folder is not a git repository.",
                "Choose the folder that was cloned."
            )
        case "git.open.unsupported":
            return (
                "This repository uses something Ferry does not support.",
                "Its files can still be opened in Browse."
            )
        case "git.state.detached":
            return (
                "The repository is not on a branch.",
                "Switch to a branch, then sync."
            )
        case "git.state.conflicts":
            return (
                "Files in this repository are still in conflict.",
                "Resolve them in the app that started the merge."
            )
        case GitCode.conflict:
            return (
                "You and somebody else changed the same files.",
                "Nothing was pushed and nothing was lost."
            )
        case GitCode.conflictMerges:
            return (
                "Your commits cannot be put on top of the new ones.",
                "Nothing was pushed and nothing was lost."
            )
        case GitCode.changesInTheWay:
            return (
                "Files you changed are different on that branch.",
                "Commit or discard them first, then switch. Nothing was changed."
            )
        case "git.pull.changes":
            return (
                "Files you changed are in the way.",
                "Commit or discard them, then sync again."
            )
        case "git.pull.diverged", "git.push.behind":
            return (
                "The server has commits you do not have yet.",
                "Sync first."
            )
        case "git.push.rejected":
            return (
                "The server did not accept the push.",
                "The branch may be protected. Make a new branch, and sync that."
            )
        case "git.push.workflow":
            return (
                "GitHub does not let this sign-in change workflow files.",
                "Sign in with a token that allows it."
            )
        case "git.upstream.gone":
            return (
                "This branch is no longer on the server.",
                "Switch to another branch, or make a new one and sync it."
            )
        case "git.branch.exists":
            return (
                "There is already a branch with that name.",
                "Choose another name."
            )
        case "git.branch.invalid":
            return (
                "That name cannot be used for a branch.",
                "Use letters, numbers, dashes and slashes, with no spaces."
            )
        case "git.branch.missing":
            return (
                "That branch is no longer there.",
                "Refresh the list and choose another."
            )
        case "git.commit.nothing":
            return (
                "There is nothing to commit.",
                "Stage a file first."
            )
        case "git.commit.message":
            return (
                "A commit needs a message.",
                "Write one, then commit."
            )
        case "git.commit.lfs":
            return (
                "A changed file is kept in large-file storage, which Ferry does not support.",
                "Commit that file with another git tool. Nothing was committed."
            )
        case "git.commit.unreadable":
            return (
                "A changed file could not be read, so nothing was committed.",
                "Look at the files in Changes, then try again."
            )
        case GitCode.identityMissing:
            return (
                "Git needs your name and email for a commit.",
                "Add them in Settings, under Git and GitHub. Nothing was committed."
            )
        case "git.discard.nothing":
            return (
                "There is nothing to discard.",
                "Refresh the list."
            )
        case "git.discard.missing":
            return (
                "Those versions are no longer kept.",
                "Discarded files are kept for a limited time."
            )
        case "git.corrupt":
            return (
                "The repository is damaged.",
                "Copy your changed files somewhere safe, then clone it again."
            )
        case "github.client.missing":
            return (
                "This build cannot sign in with a code.",
                "Sign in with a token instead."
            )
        case "github.sign-in.unavailable":
            return (
                "GitHub does not offer a code just now.",
                "Sign in with a token instead."
            )
        case "git.commit.too-large":
            return (
                "A changed file is larger than 100 MB, which GitHub does not accept.",
                "Move it out of the repository, then sync again. Nothing was committed."
            )
        case "github.sign-in.denied":
            return (
                "GitHub was told not to allow it.",
                "Start again to get a new code."
            )
        case "github.sign-in.expired":
            return (
                "The code is too old.",
                "Start again to get a new code."
            )
        case "github.token.refused":
            return (
                "GitHub did not accept the sign-in.",
                "Sign in again."
            )
        case "github.account.missing":
            return (
                "You are not signed in to GitHub.",
                "Sign in first."
            )
        case "github.not-github":
            return (
                "This repository is not on GitHub.",
                "Pull requests are for GitHub only."
            )
        case "github.permission":
            return (
                "Your sign-in does not allow that on GitHub.",
                "Sign in again with a token that allows it."
            )
        case "github.rate-limited":
            return (
                "GitHub asked Ferry to slow down.",
                "Wait a few minutes, then try again."
            )
        case "github.pull-request.refused":
            return (
                "GitHub did not accept the pull request.",
                "Check the two branches, then try again."
            )
        case "github.pull-request.exists":
            return (
                "This branch already has a pull request.",
                "It is in the list of pull requests."
            )
        case "github.pull-request.nothing":
            return (
                "The branch has nothing new for a pull request.",
                "Commit something on it, and sync, first."
            )
        case "github.unavailable":
            return (
                "GitHub is not answering properly.",
                "Try again later."
            )
        case _ where code.hasPrefix("git.state."):
            return (
                "Another app started something here and did not finish.",
                "Finish it there. Until then Ferry only opens the folder."
            )
        default: break
        }
        // The general advice speaks of folders, which would mislead here.
        switch kind() {
        case .auth: return ("The sign-in was not accepted.", "Check the user name and token, or sign in again.")
        case .unreachable: return ("The server is not answering.", "Check the connection, then try again.")
        case .notFound: return ("That is no longer there.", "Refresh and try again.")
        case .permission:
            return ("The server did not allow that.", "Check what your account may do in this repository.")
        case .conflict: return ("The repository changed meanwhile.", "Nothing was lost. Refresh and try again.")
        case .unsupported: return ("Ferry cannot do that with this repository.", "Use another git tool for it.")
        default: return nil
        }
    }
}
