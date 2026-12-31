# A VMR is a root repo with a declared manifest

A VMR was a plain directory outside Git whose child repos were discovered by scanning for subdirectories containing `.git`, so nothing about the VMR itself was versioned: membership could not be shared or cloned, and top-level files had no home. We made the VMR root a required Git repository — the root repo — which commits a `.gitvmr` manifest declaring each child repo by path and remote URL, and which takes part in every VMR operation, so a VMR behaves like a single Git repository. The manifest is authoritative and versions which repos belong, never which commits they are at: child repos stay independent.

## Considered Options

- **Submodules, or submodule-style commit pinning** — rejected: pinning brings detached heads, "modified content" noise, and two-phase commits, and contradicts the premise that child repos stay independent.
- **Keep the flat directory, with an optional root repo** — rejected: two root shapes double every path through routing, worktrees, and clone for little gain.
- **Keep discovery, with the manifest only recording URLs for clone** — rejected: two sources of truth for membership drift apart.

## Why not build on submodules

We revisited submodules once clone was built, hoping to replace our own code with `git submodule`, and tested two variants that avoid pinning against git 2.56.1:

- **`.gitmodules` without committed gitlinks** does not work. `git submodule init`, `update`, `status`, and `foreach`, and `git clone --recurse-submodules`, take their submodules from the index rather than from `.gitmodules`, so they succeed without doing anything. A gitlink left staged but uncommitted goes into the next plain `git commit`.
- **A gitlink committed once, with `ignore = all`,** avoids status noise and conflicts, but:
  - a plain recursive clone checks out the stale pin on a detached HEAD, and fails once that commit is gone from the remote;
  - `git submodule update` takes a child repo off its branch;
  - each worktree gets its own clone of the child repo, so worktrees share no branches; `git worktree move` refuses, and `git worktree remove` needs `--force`, which deletes unpushed commits;
  - a repo without commits cannot be added, and one without a URL fails a recursive clone.

The code it would replace is small: relative URL resolution and a parallel `git clone`. Revisit this if a VMR must be cloneable without git-vmr, or if a root repo commit must reproduce the exact state of every child repo.
