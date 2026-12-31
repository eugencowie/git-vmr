# Commands follow the manifest, and an unusable one gets in the way as little as possible

The manifest is an ordinary file in the root repo, so git changes it: each branch has its own, a merge can leave it in conflict, and an older commit may have none. We decided how commands cope by looking at how `git submodule` handles `.gitmodules`.

- **Root first.** `switch`, `pull`, `merge`, `rebase`, and `reset` run in the root repo, read its manifest again, then run in the child repos it now declares. Running over the membership from before left a child repo that only the target branch declares on its old branch, so the next commit went to the wrong place. With `submodule.recurse`, git follows the target commit's submodules too. A repo that leaves the membership is left as it is.
- **No manifest stops the command after the root repo**, before any child repo changes, with the git command that goes back: `git switch -`, for example, or `git merge --abort` if a merge stopped partway.
- **A manifest in conflict is read from `HEAD`**, with a warning, so `status`, `diff`, and `add` work while the conflict is resolved. Only declaring and undeclaring refuse, because staging the file would mark it as resolved; git refuses to edit an unmerged `.gitmodules` for the same reason. `git submodule status` and `foreach` fail during a conflict, which we did not copy: here every command depends on the manifest.
- **New entries go in name order**, in the manifest and the ignore files, so branches that each declare a repo often merge without a conflict.
- **An unknown key is a warning.** An error would stop every command for everyone on an older version as soon as a new key is committed. Git ignores unknown keys without a word, which would hide a typo such as `ulr`.
- **`add -A` never declares.** Every repo in the directory joined the shared manifest by accident, and a repo left over from another branch was declared again. `git submodule add` always names its repo. A pattern that git expands, such as `git vmr add '*'`, does not name one either.
- **Missing child repos are reported by `status` and by a command that changes which are missing**, not by every command: leaving a repo out is a choice. `git status` says nothing about submodules that are not initialized.

Worktree roots follow the same idea: each has its own manifest, so each can declare a child repo that the main root does not have. `git vmr clone` in a worktree root puts the repo in the main root and adds a child worktree on the root repo's branch, so that removing the worktree root loses no repo. If the new clone has that branch checked out, it is detached, as git allows a branch in one worktree only. The main root's manifest is not changed, so the repo is undeclared there until its branch declares it.

## Considered Options

- **Stop if any child repo cannot switch**, as git does with `submodule.recurse` — rejected: child repos are independent, and every other command does what it can and reports the rest.
- **Switch the child repos first** — rejected: which ones to switch is only known from the target's manifest.
- **`git switch` overwriting ignored files in the root repo**, its default — rejected: child repos are ignored files to the root repo, so a branch that tracks files at a child repo's path would overwrite its uncommitted work. `switch` passes `--no-overwrite-ignore` there.
- **Refuse `clone` in a worktree root**, or clone straight into it — rejected: refusing leaves no way to get a repo that only that branch declares, and a full repo inside a worktree root blocks removing it.
