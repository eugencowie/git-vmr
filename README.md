# git-vmr: multi-repo flexibility with monorepo ergonomics

git-vmr is a Git CLI wrapper for interacting with multiple repositories as a single unified workspace, combining the flexibility of independent repositories with the ergonomics of a monorepo.

<div class="oranda-hide">

## Install

On macOS and Linux:

```sh
curl https://eugencowie.github.io/git-vmr/install.sh | sh
```

On Windows in PowerShell:

```powershell
irm https://eugencowie.github.io/git-vmr/install.ps1 | iex
```

</div>

## How it works

A virtual monorepo (VMR) is an ordinary Git repository, the *root repo*, with your other repositories cloned inside it as *child repos*:

```text
my-vmr/
├── .git/
├── .gitvmr       # declares the child repos
├── .gitignore    # keeps them out of the root repo
├── .ignore       # keeps them visible to search tools such as ripgrep and fd
├── README.md     # any other file you want to share
├── backend/      # child repo
└── frontend/     # child repo
```

Commands run across all of them as if they were one repository: `git vmr switch -c feature` creates the branch everywhere, and `git vmr status` shows every change in one list.

The root repo commits a `.gitvmr` file that declares each child repo by name, path and, optionally, URL. A URL starting with `./` or `../` is relative to the root repo's own.

```toml
[repo.backend]
path = "backend"
url = "https://github.com/example/backend.git"

[repo.frontend]
path = "frontend"
url = "../frontend.git"
```

Git blocks child repo URLs that are local paths, as it does for submodules. If you trust the root repo and need them, run `git config --global protocol.file.allow always`.

The file never records which commit a child repo is at, so child repos stay independent: there are no detached heads, and no pins to update.

### Create a virtual monorepo

Run `git vmr init` in the directory that holds your repositories. It creates the root repo and declares every repository already there. Then commit the result, add a remote, and push:

```sh
git vmr init
git add .gitvmr .gitignore .ignore
git commit -m "Create virtual monorepo"
git remote add origin <url>
git push -u origin HEAD
```

Anyone can now get the whole workspace with `git vmr clone <url>`.

### Add and remove child repos

| To | Run |
| -- | --- |
| Declare a repository you cloned or created inside the VMR | `git vmr add <path>` |
| Stop treating a child repo as part of the VMR, keeping its directory | `git vmr rm --cached <path>` |
| Clone the child repos that are declared but missing, for example after a pull | `git vmr clone` |

In a worktree made with `git vmr worktree add`, `git vmr clone` clones a missing child repo into the main VMR and adds a worktree of it.

`add` and `rm --cached` only stage the change to `.gitvmr`; commit it like any other. `git vmr add -A` never declares a repository, and mentions those it skipped. To keep one local without being reminded, add it to `.gitignore`.

Each branch has its own `.gitvmr`. `switch`, `pull`, `merge`, `rebase` and `reset` therefore run in the root repo first, then in the child repos its `.gitvmr` now declares.

### Upgrade from 0.12 or earlier

Earlier versions had no root repo, and found child repos by looking for them. To convert a VMR, run `git vmr init` in its root and commit the result as above. First remove any worktrees made with `git vmr worktree add`, using `git worktree remove` in each repository, and create them again afterwards.

## Commands

These are common git-vmr commands used in various situations:

### Start a working area

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| [clone](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-clone.md) | Clone a virtual monorepo into a new directory | ✅ |
| [init](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-init.md) | Create an empty virtual monorepo or reinitialize an existing one | ✅ |
| [worktree](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-worktree.md) | Manage multiple working trees | ✅ |

### Work on the current change

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| [add](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-add.md) | Add file contents to the index | ✅ |
| [mv](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-mv.md) | Move or rename a file, a directory, or a symlink | ✅ |
| [restore](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-restore.md) | Restore working tree files | ✅ |
| [rm](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-rm.md) | Remove files from the working tree and from the index | ✅ |

### Examine the history and state

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| bisect  | Use binary search to find the commit that introduced a bug | ❌ |
| diff    | Show changes between commits, commit and working tree, etc | ❌ |
| grep    | Print lines matching a pattern | ❌ |
| log     | Show commit logs | ❌ |
| show    | Show various types of objects | ❌ |
| [status](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-status.md) | Show the working tree status | ✅ |

### Grow, mark and tweak your common history

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| backfill| Download missing objects in a partial clone | ❌ |
| [branch](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-branch.md) | List, create, or delete branches | ✅ |
| [commit](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-commit.md) | Record changes to the repository | ✅ |
| [merge](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-merge.md) | Join two or more development histories together | ✅ |
| [rebase](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-rebase.md) | Reapply commits on top of another base tip | ✅ |
| [reset](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-reset.md) | Set `HEAD` or the index to a known state | ✅ |
| [switch](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-switch.md) | Switch branches | ✅ |
| [tag](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-tag.md) | Create, list, delete or verify tags | ✅ |

### Collaborate

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| [fetch](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-fetch.md) | Download objects and refs from another repository | ✅ |
| [pull](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-pull.md) | Fetch from and integrate with another repository or a local branch | ✅ |
| [push](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-push.md) | Update remote refs along with associated objects | ✅ |

### Unique commands

| Command | Description | Supported? |
| ------- | ----------- | ---------- |
| [foreach](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git-submodule.md) | Evaluates an arbitrary shell command in each checked out repository | ✅ |

[docs/parity/git.md](https://github.com/eugencowie/git-vmr/blob/main/docs/parity/git.md) lists available subcommands. See `docs/parity/git-<command>.md` to read about a specific subcommand or concept.

## Analytics

To support early development, versions prior to `1.0` have anonymous, privacy-respecting usage analytics powered by [Aptabase](https://aptabase.com) enabled by default. Once version `1.0` is released, analytics will be disabled by default on both new and existing installations unless you have explicitly opted in.

Collected data consists of a single `command_finished` event with `name`, `success`, `duration_ms`, and boolean properties for used flags such as `force_flag` and `working_dir_global_flag`. No flag values, paths, repository names, remotes, branches, commit identifiers, commit messages, shell commands, or error text are collected. The Aptabase SDK annotates each event with the app version, SDK version, operating system name, operating system version, locale, debug flag, timestamp, and session ID. Session IDs are reused across command invocations within Aptabase's four-hour session window.

To opt out, add this to your `~/.config/git-vmr/config.toml`:

```toml
[analytics]
enabled = false
```

## License

This program is free software; you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation; version 2.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.

You should have received a copy of the GNU General Public License along with this program; if not, see <https://www.gnu.org/licenses/>.
