use super::{Declaration, Membership, RepoPath, RepoUrl};
use crate::git::Git;
use anyhow::Result;
use std::path::Path;

/// What declaring an undeclared repo would do.
pub enum Candidate
{
    /// It can be declared, like this.
    Declarable(Declaration),
    /// The root repo tracks files under its directory, which git goes on
    /// treating as part of the root repo.
    Tracked,
    /// The manifest cannot hold it, for this reason.
    Undeclarable(String)
}

/// Why a [`Candidate::Tracked`] repo is not declared.
pub const TRACKED: &str = "the root repo tracks files under it";

impl Candidate
{
    /// Assesses the undeclared repo `name` against `membership`. Its name
    /// and path are both its directory name, and its URL its `origin`
    /// without any credentials, if it has one.
    pub fn assess(
        git: &Git,
        membership: &Membership,
        name: &str
    ) -> Result<Candidate>
    {
        // Require a directory the root repo does not track files under
        let root = &membership.root().absolute_path;
        if git.tracks_under(root, name)?
        {
            return Ok(Candidate::Tracked);
        }

        // Require a repo other than the root repo, whose worktree roots can
        // sit inside the VMR too
        if git.is_worktree_of(&root.join(name), root)?
        {
            return Ok(Candidate::Undeclarable(
                "it is a worktree root of this VMR".to_owned()
            ));
        }

        // Require a name the manifest accepts and has not given another repo
        let path = match RepoPath::parse(name.to_owned())
        {
            Ok(path) => path,
            Err(reason) => return Ok(Candidate::Undeclarable(reason))
        };
        if let Some(other) = membership.path_named(name)
        {
            return Ok(Candidate::Undeclarable(format!(
                ".gitvmr already uses that name for '{other}'"
            )));
        }

        // Take its origin URL, if it has a non-empty one
        let url = git
            .origin_url(&root.join(name))?
            .and_then(|url| RepoUrl::parse(url).ok())
            .map(RepoUrl::without_credentials);

        Ok(Candidate::Declarable(Declaration {
            name: name.to_owned(),
            path,
            url
        }))
    }
}

impl Git
{
    /// Whether the repo at `path` is a linked worktree of the one at `root`.
    fn is_worktree_of(&self, path: &Path, root: &Path) -> Result<bool>
    {
        // A linked worktree has a `.git` file
        if !path.join(".git").is_file()
        {
            return Ok(false);
        }

        // It shares the repository of the worktree it was added from
        let repository = |dir: &Path| {
            self.stdout(dir, [
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir"
            ])
        };
        Ok(repository(path)? == repository(root)?)
    }

    /// Whether the root repo tracks anything at or under `path` — a
    /// directory both repos would claim, since ignore rules do not untrack
    /// files.
    fn tracks_under(&self, root: &Path, path: &str) -> Result<bool>
    {
        let tracked = self.stdout(root, [
            "--literal-pathspecs",
            "ls-files",
            "-z",
            "--",
            path
        ])?;

        Ok(!tracked.is_empty())
    }
}
