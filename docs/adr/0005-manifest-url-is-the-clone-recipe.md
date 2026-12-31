# The manifest URL is the clone recipe; `origin` is local

A child repo's URL lives in two places: the manifest, which is committed and shared, and the child repo's own `origin`, which is local. We treat the manifest URL as the shared recipe for cloning and `origin` as what fetch, pull, and push use. The two may differ, and only an explicit command changes a URL already in the manifest: a remote changed with plain git stays local, and git-vmr neither syncs it nor warns about it. This is git's own model for submodules, where `.gitmodules` and a submodule's `origin` can differ, and `git submodule set-url` changes both on purpose.

## Considered Options

- **The manifest is authoritative, and git-vmr keeps every child repo's `origin` in sync** — rejected: it would overwrite deliberate local changes, such as pointing a child repo at a fork.
- **The child repo's `origin` is authoritative, and commands such as `add` refresh the manifest from it** — rejected: a personal fork would leak into the shared manifest.
- **Report differences whenever a workspace opens** — rejected: it adds a git call per child repo to every command, for something git itself does not report. Only the remote listing shows them.
