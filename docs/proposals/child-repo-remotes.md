# Child repo remotes

## Why

A VMR should behave like a single Git repository, from `git init` to setting a remote and pushing. After `docs/proposals/root-repo-manifest.md`, there is still no way to create a child repo in one step, to give the root repo and its child repos their remotes together, or to change a child repo's URL in both the manifest and its `origin`.

This follows step 5 (worktrees) of that proposal, and builds on step 4, which makes a declaration's URL optional. ADR `docs/adr/0005-manifest-url-is-the-clone-recipe.md` records the URL model.

## What Changes

- **BREAKING** `git vmr init <dir>` inside a VMR creates a child repo instead of a VMR inside a VMR.
- `git vmr remote` is a new command that sets and lists the remotes of member repos, and keeps manifest URLs in step when it changes a child repo's `origin`.
- Declaring a child repo writes a relative URL when that means the same thing as its `origin`.

## Design

### Init inside a VMR

- For a directory that can be a child repo, `init` runs `git init` there and declares it without a URL. Declaring writes the manifest entry and ignore line and stages both in the root repo, as `add` does.
- Whether a directory can be a child repo is one rule with one owner. Today that means the first level of the VMR root; anything deeper that the root repo owns is refused. Nested paths will be allowed eventually, and widening the rule must not require changing `init`.
- A target inside a child repo is always refused, with a hint to use plain `git init`: the directory belongs to that child repo, even once nested paths are allowed.
- At the VMR root, `init` still reinitializes.

### Remote commands

A remote command acts on the member repo that owns the working dir, as `git remote` acts on the repository it runs in. It takes no path argument; `-C backend` selects a child repo.

- **At the VMR root**, `git vmr remote add origin <url>` and `git vmr remote set-url origin <url>` change the root repo's `origin`. Each child repo whose manifest URL is relative then has its `origin` set to the resolved URL. A child repo with an absolute URL or no URL is left alone and reported as skipped, with the reason.
- **In a child repo**, they change its `origin` and its manifest URL, and stage the manifest in the root repo. Apart from declaring, this is the only way git-vmr changes a manifest URL.
- **Listing.** `git vmr remote -v` lists every member repo's remotes and flags each child repo whose `origin` differs from its resolved manifest URL. No other command reports the difference.

### Relative URLs when declaring

When `add` or `init` declares a child repo whose `origin` is exactly what `../<path>` resolves to against the root repo's `origin`, it writes `url = "../<path>"` rather than the absolute URL. Clones are identical, and the VMR keeps working when the whole set of repos is forked or mirrored. Otherwise it writes the `origin` URL as it is.

## Later

- A sync command, like `git submodule sync`, that resets each child repo's `origin` to its manifest URL. `remote add` already covers child repos with relative URLs, so nothing needs it yet.
