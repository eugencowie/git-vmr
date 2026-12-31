# A VMR is a root repo with a declared manifest

A VMR was a plain directory outside Git whose child repos were discovered by scanning for subdirectories containing `.git`, so nothing about the VMR itself was versioned: membership could not be shared or cloned, and top-level files had no home. We made the VMR root a required Git repository — the root repo — which commits a `.gitvmr` manifest declaring each child repo by name, path, and, optionally, remote URL, and which takes part in every VMR operation, so a VMR behaves like a single Git repository. The manifest is authoritative and versions which repos belong, never which commits they are at: child repos stay independent.

## Considered Options

- **Submodules, or submodule-style commit pinning** — rejected: pinning brings detached heads, "modified content" noise, and two-phase commits, and contradicts the premise that child repos stay independent.
- **Keep the flat directory, with an optional root repo** — rejected: two root shapes double every path through routing, worktrees, and clone for little gain.
- **Keep discovery, with the manifest only recording URLs for clone** — rejected: two sources of truth for membership drift apart.

## Why not build on submodules

We revisited submodules once clone was built, hoping to replace our own code with `git submodule`, and tested two variants that avoid pinning against git 2.56.1:

- **`.gitmodules` without committed gitlinks** does not work. `git submodule init`, `update`, `status`, and `foreach`, and `git clone --recurse-submodules`, take their submodules from the index rather than from `.gitmodules`, so they succeed without doing anything. A gitlink left staged but uncommitted goes into the next plain `git commit`.
- **A gitlink committed once, with `ignore = all`,** works if git-vmr avoids git's submodule commands. `git submodule update` and a plain recursive clone check out the stale pin on a detached HEAD, and fail once that commit is gone from the remote. `git submodule add` needs a URL and a commit. A worktree gets its own clone of each submodule, sharing no branches, and git refuses to move it. A prototype did all of this itself instead, and passed the integration tests that did not depend on the file format or fixtures, apart from the problems below.

We rejected the second variant after prototyping it, because git then treats child repos as its own:

- **Ordinary git commands in the root repo can move or delete child repos.** `git rm -r .` deletes their directories, ignored files such as `.env` included, and with `-f` untracked and changed files too, and `git reset --hard` with `submodule.recurse` set checks out the stale pin. git-vmr can guard its own commands, but not what IDEs, scripts, and coding agents run. Ignored directories are left alone by all of these.
- **It conflicts more.** Two branches that add the same repo at different commits conflict on the pin, and git appends to `.gitmodules`, so branches that add different repos conflict too. Avoiding both takes a dummy pin, which breaks the links hosting sites show, and our own `.gitmodules` editor.
- **It saves little.** The prototype had about 670 fewer lines of production code out of 10,000, before fixing these problems. Routing, membership, cloning, and worktrees stay, and moving and removing worktrees needs our own safety checks.

What we give up is a familiar format, child repos that hosting sites recognize, and not having to manage ignore files. Used only through git-vmr, submodules would be a workable design, so this rests mostly on the first point. Revisit it if a VMR must be cloneable without git-vmr, or if a root repo commit must reproduce the exact state of every child repo.
