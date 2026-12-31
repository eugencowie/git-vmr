# The manifest URL is the clone recipe; `origin` is local

A child repo's URL lives in two places: the manifest, which is committed and shared, and the child repo's own `origin`, which is local. We treat the manifest URL as the shared recipe for cloning and `origin` as what fetch, pull, and push use. The two may differ, and only an explicit command changes a URL already in the manifest: a remote changed with plain git stays local, and git-vmr neither syncs it nor warns about it. This is git's own model for submodules, where `.gitmodules` and a submodule's `origin` can differ, and `git submodule set-url` changes both on purpose.

Declaring copies `origin` into the manifest without any user name or password in an HTTP URL: the manifest is committed, and they are often a personal access token. Git saves submodule URLs verbatim. A relative `origin`, such as `../lib.git`, is left out with a warning: git resolves it against the child repo, and the manifest would resolve it against the root repo's `origin`.

## Considered Options

- **The manifest is authoritative, and git-vmr keeps every child repo's `origin` in sync** — rejected: it would overwrite deliberate local changes, such as pointing a child repo at a fork.
- **The child repo's `origin` is authoritative, and commands such as `add` refresh the manifest from it** — rejected: a personal fork would leak into the shared manifest.
- **Report differences whenever a workspace opens** — rejected: it adds a git call per child repo to every command, for something git itself does not report.

## Relative URLs

A manifest URL starting with `./` or `../` resolves against the root repo's `origin`, by git's rules for relative submodule URLs, with two deliberate differences:

- **Only `origin` counts.** Git prefers the current branch's upstream remote. Always using `origin` means a manifest gives the same URLs on every branch.
- **No `origin` is a failure for that child repo.** Git warns, then resolves against the superproject's own directory. For a clone that would leave the child repo's `origin` pointing at a local folder, so later fetches and pushes would go there.

## A manifest is not trusted

Whoever can commit to a root repo chooses the URLs and paths that everyone who clones it uses, so they get no more trust than git gives a `.gitmodules` file:

- **Local URLs are blocked by default.** A child repo URL that is a local path, or a relative one that resolves to a local path, needs `git config --global protocol.file.allow always`. We set `GIT_PROTOCOL_FROM_USER=0` on child clones, as `git submodule` does, so git applies the user's own `protocol.*` settings; it has blocked local URLs there by default since CVE-2022-39253. The URL given to `git vmr clone` itself is not affected.
- **Nothing in the manifest reaches git as an option, or leads outside the VMR.** A URL or path that starts with `-` is an error, as is `.git` as a path, in any spelling that Windows or macOS takes for it, and a child repo is never cloned through a symlink.
