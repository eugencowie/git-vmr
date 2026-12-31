use crate::git::report::{
    FailureReport, OnEmpty, Streams, SuccessReport, command_result
};
use crate::git::{
    Git, GitCommandResult, Head, RepoOutcome, git_path_arg, git_style_path,
    skip_message
};
use crate::render::{self, Rendered, outcomes};
use crate::vmr::{Membership, RepoKind, Vmr};
use crate::workspace::{Repo, Workspace};
use anyhow::{Context, Result, anyhow, bail};
use path_clean::PathClean;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// One member repo's entry under a VMR root, as gathered for listing.
#[derive(Clone, Eq, PartialEq)]
pub struct WorktreeRootEntry
{
    pub repo: String,
    pub head: Head
}

/// What `worktree remove` does besides removing: how hard it tries, and
/// whether it deletes the branches the worktrees had checked out.
pub struct RemoveOptions
{
    pub force: u8,
    pub branches: BranchFate
}

/// What becomes of a removed worktree's branch.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum BranchFate
{
    Keep,
    Delete,
    ForceDelete
}

/// The worktree roots of one VMR: the root repo's worktrees, each holding a
/// child worktree per child repo at `<root>/<child repo path>`. Owns that
/// layout and the materialize → move → dissolve lifecycle.
pub struct WorktreeRoots<'a>
{
    git: &'a Git,
    /// The root repo's worktrees, its main one first.
    roots: Vec<ListedWorktree>,
    /// The root repo, where git is run on its worktrees: its main one, as
    /// the one a command was invoked from may be the one it removes.
    root_repo: Repo,
    /// Where each child repo is checked out: the main VMR root, or the VMR
    /// root the command was invoked from for one declared only there.
    children: Vec<Repo>
}

impl<'a> WorktreeRoots<'a>
{
    /// Finds the worktree roots of the VMR that `workspace` opened, from its
    /// main root or a worktree root.
    pub fn find(workspace: &'a Workspace<'a>) -> Result<Self>
    {
        // List the root repo's worktrees
        let git = workspace.git();
        let roots = git.worktree_list(workspace.root())?;
        let main = main_path(&roots, workspace.root());

        // Take the child repos of the main root, then any others declared
        // where the command was invoked. The main root's checkout may have no
        // manifest to read
        let mut children = Vec::new();
        if comparable_path(main) != comparable_path(workspace.root())
            && let Ok(Some(vmr)) = Vmr::at(main)
            && let Ok(manifest) = vmr.manifest(git)
        {
            children.extend_from_slice(
                Membership::read(vmr.path(), &manifest)?.children()
            );
        }
        for repo in workspace.children()
        {
            if !children.iter().any(|known| name(known) == name(repo))
            {
                children.push(repo.clone());
            }
        }

        Ok(WorktreeRoots { git, root_repo: Repo::root(main), roots, children })
    }

    /// How many member repos a complete VMR root holds.
    pub fn repo_count(&self) -> usize
    {
        self.children.len() + 1
    }

    /// Materializes a worktree root at `target`: a worktree of the root repo,
    /// then a child worktree for each child repo that worktree's manifest
    /// declares. With no explicit branch or commit-ish, the branch is
    /// inferred from the target's basename: each member repo checks the
    /// inferred branch out if it already has it, and creates it otherwise.
    pub fn add(
        &self,
        target: &Path,
        branch: Option<&str>,
        commit_ish: Option<&str>
    ) -> Result<Rendered>
    {
        // Choose what each member repo checks out
        let mode = match (branch, commit_ish)
        {
            (Some(branch), commit_ish) => AddMode::NewBranch {
                branch: branch.to_owned(),
                commit_ish: commit_ish.map(str::to_owned)
            },
            (None, Some(commit_ish)) =>
                AddMode::CommitIsh(commit_ish.to_owned()),
            (None, None) => AddMode::InferredBranch(
                target
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .context(
                        "fatal: worktree target path must have a basename"
                    )?
            )
        };

        // Add the root repo's worktree, and nothing else if that fails
        let added = self.git.worktree_add(&self.root_repo, target, &mode);
        if !succeeded(&added)
        {
            let children = self.children.iter().map(|repo| repo.path.as_str());
            return outcomes(
                vec![added],
                children.chain([self.root_repo.path.as_str()])
            );
        }

        // Read its manifest, which may differ from the main root's
        let declarations = match checked_out_manifest(self.git, target)
        {
            Ok(manifest) => manifest,
            Err(error) =>
                return render::after(
                    outcomes(vec![added], [self.root_repo.path.as_str()]),
                    Err(error)
                ),
        };

        // Add a child worktree for each child repo it declares, at the path
        // it declares, matching by name since paths can differ by branch
        let children = declarations
            .par_iter()
            .map(|declared| {
                let Some(repo) = self
                    .children
                    .iter()
                    .find(|repo| name(repo) == name(declared))
                else
                {
                    return Ok(skip_message(
                        &declared.path,
                        "not cloned".to_owned()
                    ));
                };
                let repo = Repo { path: declared.path.clone(), ..repo.clone() };
                self.git.worktree_add(&repo, &declared.absolute_path, &mode)
            })
            .collect::<Vec<_>>();

        // Report against every member repo of the new root
        outcomes(
            [added].into_iter().chain(children).collect(),
            declarations
                .iter()
                .map(|repo| repo.path.as_str())
                .chain([self.root_repo.path.as_str()])
        )
    }

    /// Dissolves the worktree root at `target`: removes its child worktrees,
    /// then the root repo's worktree, but only when every child removal
    /// succeeded. Git deletes whatever is left in the directory along with
    /// that worktree, so anything that would lose work is refused up front.
    /// Branches are deleted where the removal succeeded.
    pub fn remove(
        &self,
        target: &Path,
        options: &RemoveOptions
    ) -> Result<Rendered>
    {
        // Refuse to lose work, before removing anything
        let root = self.linked_root(target)?;
        let children = self.child_worktrees(&root.path)?;
        if root.locked && options.force < 2
        {
            bail!(
                "fatal: '{}' is locked\n\
                 hint: use -f -f to remove it anyway, or unlock it first",
                target.display()
            );
        }
        if options.force == 0
            && root.path.exists()
            && self.git.has_changes(&root.path, &children)?
        {
            bail!(
                "fatal: '{}' contains modified or untracked files, use --force \
                 to delete it",
                target.display()
            );
        }

        // Remove child worktrees
        let mut results = children
            .par_iter()
            .map(|child| {
                self.git.worktree_remove(
                    &child.repo,
                    &child.worktree.path,
                    options.force
                )
            })
            .collect::<Vec<_>>();

        // Remove the root repo's worktree once it holds no other
        if results.iter().all(succeeded)
        {
            results.push(self.git.worktree_remove(
                &self.root_repo,
                &root.path,
                options.force
            ));
        }

        // Delete the branches of the worktrees that were removed. An unborn
        // or detached head has none
        if options.branches != BranchFate::Keep
        {
            let force = options.branches == BranchFate::ForceDelete;
            let deletions = children
                .iter()
                .map(|child| (&child.repo, &child.worktree))
                .chain([(&self.root_repo, root)])
                .zip(&results)
                .filter(|(_, result)| succeeded(result))
                .filter_map(|((repo, worktree), _)| match &worktree.head
                {
                    Some(Head::Branch(branch)) => Some((repo, branch)),
                    Some(Head::Unborn(_) | Head::Detached(_)) | None => None
                })
                .collect::<Vec<_>>()
                .par_iter()
                .map(|(repo, branch)| {
                    self.git.delete_branch(repo, branch, force)
                })
                .collect::<Vec<_>>();
            results.extend(deletions);
        }

        outcomes(results, self.scope(&children))
    }

    /// Moves the worktree root at `source` to `destination`, or into it if it
    /// is a directory: moves the root repo's worktree, which carries the
    /// child worktrees along, then tells each child repo where its worktree
    /// went. Moving again after that was interrupted finishes it.
    pub fn move_root(
        &self,
        source: &Path,
        destination: &Path,
        force: u8
    ) -> Result<Rendered>
    {
        // Resume a move whose child worktrees were not all repaired
        if !source.exists()
            && self.linked_root(source).is_err()
            && self.linked_root(destination).is_ok()
        {
            let children = self.child_worktrees(source)?;
            return outcomes(
                self.repair(&children, destination),
                self.scope(&children)
            );
        }

        // Refuse to move locked child worktrees, which git would not notice
        let root = self.linked_root(source)?;
        let children = self.child_worktrees(&root.path)?;
        if force < 2
            && let Some(child) =
                children.iter().find(|child| child.worktree.locked)
        {
            bail!(
                "fatal: child worktree '{}' is locked\n\
                 hint: use -f -f to move it anyway, or unlock it first",
                child.repo.path
            );
        }

        // Move into an existing directory, as git does
        let destination = if destination.is_dir()
        {
            destination.join(
                source
                    .file_name()
                    .context("fatal: worktree path must have a basename")?
            )
        }
        else
        {
            destination.to_path_buf()
        };

        // Move the root repo's worktree, then repair the child worktrees
        let moved = self.git.worktree_move(
            &self.root_repo,
            &root.path,
            &destination,
            force
        );
        let mut results = Vec::new();
        if succeeded(&moved)
        {
            results = self.repair(&children, &destination);
        }
        results.insert(0, moved);

        outcomes(results, self.scope(&children))
    }

    /// Gathers the heads of every VMR root's member repos: the root repo's
    /// worktrees, and the child worktrees each one holds.
    pub fn list(&self) -> Result<BTreeMap<PathBuf, Vec<WorktreeRootEntry>>>
    {
        // Start with the root repo's worktrees; a bare one has no head
        let mut groups = self
            .roots
            .iter()
            .filter_map(|root| {
                let head = root.head.clone()?;
                let repo = self.root_repo.path.clone();
                let entry = WorktreeRootEntry { repo, head };
                Some((comparable_path(&root.path), (&root.path, vec![entry])))
            })
            .collect::<BTreeMap<_, _>>();

        // Add each child worktree that sits directly inside one
        let listed = self
            .children
            .par_iter()
            .map(|repo| self.git.worktree_list(&repo.absolute_path))
            .collect::<Result<Vec<_>>>()?;
        for (repo, worktrees) in self.children.iter().zip(listed)
        {
            for worktree in worktrees
            {
                let path = comparable_path(&worktree.path);
                if let Some(parent) = path.parent()
                    && let Some((_, entries)) = groups.get_mut(parent)
                    && let Some(head) = worktree.head
                {
                    entries.push(WorktreeRootEntry {
                        repo: repo.path.clone(),
                        head
                    });
                }
            }
        }

        // Key them by the paths git reports
        Ok(groups
            .into_values()
            .map(|(path, entries)| (path.clone(), entries))
            .collect())
    }

    /// The worktree root at `path`: a worktree of the root repo, but not its
    /// main one, which nothing here removes or moves.
    fn linked_root(&self, path: &Path) -> Result<&ListedWorktree>
    {
        // Look for it among the root repo's worktrees
        let wanted = comparable_path(path);
        let Some(index) = self
            .roots
            .iter()
            .position(|root| comparable_path(&root.path) == wanted)
        else
        {
            bail!("fatal: '{}' is not a worktree root", path.display());
        };

        // Refuse the main one, which git lists first
        if index == 0
        {
            bail!("fatal: '{}' is the main VMR root", path.display());
        }

        Ok(&self.roots[index])
    }

    /// The child worktrees directly inside the VMR root at `root`, by path:
    /// those of known child repos, including any whose directory is gone,
    /// and of any other repo found there. Fails if `root` holds anything git
    /// would delete or break along with it: a repo that is not a worktree,
    /// or another worktree root.
    fn child_worktrees(&self, root: &Path) -> Result<Vec<ChildWorktree>>
    {
        // List the worktrees of each repo on disk there, and of each known one
        let on_disk = fs::read_dir(root)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.join(".git").exists());
        let known = self.children.iter().map(|repo| repo.absolute_path.clone());
        let listed = on_disk
            .chain(known)
            .collect::<Vec<_>>()
            .par_iter()
            .map(|path| self.git.worktree_list(path))
            .collect::<Result<Vec<_>>>()?;

        // Keep each worktree directly inside the root, once
        let wanted = comparable_path(root);
        let mut children = BTreeMap::new();
        for worktrees in listed
        {
            let main = main_path(&worktrees, root).to_path_buf();
            for (index, worktree) in worktrees.into_iter().enumerate()
            {
                // Compare locations
                let path = comparable_path(&worktree.path);
                let Some(name) = path.file_name()
                else
                {
                    continue;
                };
                if path.parent() != Some(wanted.as_path())
                {
                    continue;
                }

                // Refuse what is not a child worktree
                let name = name.to_string_lossy().into_owned();
                if comparable_path(&main)
                    == comparable_path(&self.root_repo.absolute_path)
                {
                    bail!(
                        "fatal: '{}' holds another worktree root, '{name}'\n\
                         hint: move or remove that one first",
                        root.display()
                    );
                }
                if index == 0
                {
                    bail!(
                        "fatal: '{name}' in '{}' is a repo of its own, not a \
                         worktree\n\
                         hint: move it out or delete it first",
                        root.display()
                    );
                }

                // Run git on it from its repo's main worktree
                children.insert(name.clone(), ChildWorktree {
                    repo: Repo {
                        absolute_path: main.clone(),
                        path: name.clone(),
                        kind: RepoKind::Child { name, url: None }
                    },
                    worktree
                });
            }
        }

        Ok(children.into_values().collect())
    }

    /// Points each child repo at its worktree inside the VMR root moved to
    /// `destination`, except one whose directory was already gone.
    fn repair(
        &self,
        children: &[ChildWorktree],
        destination: &Path
    ) -> Vec<GitCommandResult>
    {
        children
            .par_iter()
            .map(|child| (&child.repo, destination.join(&child.repo.path)))
            .filter(|(_, path)| path.exists())
            .map(|(repo, path)| self.git.worktree_repair(repo, &path))
            .collect()
    }

    /// The member repos of a VMR root holding `children`, which an operation
    /// on it reports against.
    fn scope<'c>(
        &'c self,
        children: &'c [ChildWorktree]
    ) -> impl Iterator<Item = &'c str>
    {
        children
            .iter()
            .map(|child| child.repo.path.as_str())
            .chain([self.root_repo.path.as_str()])
    }
}

/// A child worktree, and the repo it is a worktree of: labelled by its path
/// in the worktree root, and located at its main worktree, which outlives it.
struct ChildWorktree
{
    repo: Repo,
    worktree: ListedWorktree
}

/// The child repos declared by the manifest checked out at `target`, placed
/// there. Fails if it has none, or an invalid one.
fn checked_out_manifest(git: &Git, target: &Path) -> Result<Vec<Repo>>
{
    // Find the manifest
    let vmr = Vmr::at(target)?.ok_or_else(|| {
        anyhow!(
            "fatal: added '{}', but it has no .gitvmr manifest, so no child \
             worktrees\n\
             hint: check out a commit that has one, or commit it first",
            target.display()
        )
    })?;

    // Place the child repos it declares
    Ok(vmr
        .manifest(git)?
        .declarations()
        .iter()
        .map(|declaration| Repo::child(vmr.path(), declaration))
        .collect())
}

/// The path of the main worktree, or of the repository itself if it is bare.
/// Git lists it first, and always lists it.
fn main_path<'p>(
    worktrees: &'p [ListedWorktree],
    fallback: &'p Path
) -> &'p Path
{
    worktrees.first().map_or(fallback, |main| &main.path)
}

/// The name the manifest gives a child repo.
fn name(repo: &Repo) -> Option<&str>
{
    match &repo.kind
    {
        RepoKind::Root => None,
        RepoKind::Child { name, .. } => Some(name)
    }
}

fn succeeded(result: &GitCommandResult) -> bool
{
    matches!(result, Ok(RepoOutcome::Success(_)))
}

enum AddMode
{
    NewBranch
    {
        branch: String,
        commit_ish: Option<String>
    },
    CommitIsh(String),
    InferredBranch(String)
}

/// Resolves symlinks, and on Windows short (`RUNNER~1`) and verbatim
/// spellings, so a user's path compares equal to the one git reports. A path
/// that no longer exists is resolved as far as its nearest ancestor that does.
fn comparable_path(path: &Path) -> PathBuf
{
    // Resolve the longest part that exists, and keep the rest as it is
    let path = path.clean();
    let resolved = path.ancestors().find_map(|ancestor| {
        let rest = path.strip_prefix(ancestor).ok()?;
        let resolved = ancestor.canonicalize().ok()?;
        Some(resolved.join(rest))
    });
    resolved.unwrap_or(path)
}

/// One record of `git worktree list`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedWorktree
{
    path: PathBuf,
    /// `None` for a bare repo.
    head: Option<Head>,
    locked: bool
}

impl Git
{
    fn worktree_add(
        &self,
        repo: &Repo,
        target: &Path,
        mode: &AddMode
    ) -> GitCommandResult
    {
        // Check an inferred branch out where it exists, and create it
        // elsewhere
        let (branch, commit_ish) = match mode
        {
            AddMode::NewBranch { branch, commit_ish } =>
                (Some(branch.as_str()), commit_ish.as_deref()),
            AddMode::CommitIsh(commit_ish) => (None, Some(commit_ish.as_str())),
            AddMode::InferredBranch(branch)
                if self.branch_exists(&repo.absolute_path, branch)? =>
                (None, Some(branch.as_str())),
            AddMode::InferredBranch(branch) => (Some(branch.as_str()), None)
        };

        // Build arguments
        let mut args = vec![OsString::from("worktree"), OsString::from("add")];
        if let Some(branch) = branch
        {
            args.push(OsString::from("-b"));
            args.push(OsString::from(branch));
        }
        args.push(git_path_arg(target));
        if let Some(commit_ish) = commit_ish
        {
            args.push(OsString::from(commit_ish));
        }

        // Run git worktree add
        let output = self.output(&repo.absolute_path, args)?;
        command_result(
            repo,
            &output,
            SuccessReport::line(
                Streams::StderrThenStdout,
                OnEmpty::Text("git worktree add succeeded")
            ),
            FailureReport::last_stderr_line("git worktree add failed")
        )
    }

    fn worktree_remove(
        &self,
        repo: &Repo,
        target: &Path,
        force: u8
    ) -> GitCommandResult
    {
        self.worktree_command(
            repo,
            forced("remove", force).chain([git_path_arg(target)]),
            SuccessReport::line(Streams::StdoutThenStderr, OnEmpty::Quiet),
            "git worktree remove failed"
        )
    }

    fn worktree_move(
        &self,
        repo: &Repo,
        source: &Path,
        destination: &Path,
        force: u8
    ) -> GitCommandResult
    {
        self.worktree_command(
            repo,
            forced("move", force)
                .chain([git_path_arg(source), git_path_arg(destination)]),
            SuccessReport::line(Streams::StdoutThenStderr, OnEmpty::Quiet),
            "git worktree move failed"
        )
    }

    /// Tells `repo` that its worktree is now at `target`. Git describes each
    /// repair on stderr, which is not worth reporting.
    fn worktree_repair(&self, repo: &Repo, target: &Path) -> GitCommandResult
    {
        self.worktree_command(
            repo,
            forced("repair", 0).chain([git_path_arg(target)]),
            SuccessReport::quiet(),
            "git worktree repair failed"
        )
    }

    fn worktree_command(
        &self,
        repo: &Repo,
        args: impl Iterator<Item = OsString>,
        success: SuccessReport,
        fallback: &'static str
    ) -> GitCommandResult
    {
        let output = self.output(
            &repo.absolute_path,
            [OsString::from("worktree")].into_iter().chain(args)
        )?;
        command_result(
            repo,
            &output,
            success,
            FailureReport::line(Streams::StderrThenStdout, fallback)
        )
    }

    /// Whether the root repo's worktree at `root` has changes that removing
    /// it would lose, apart from the child worktrees themselves.
    fn has_changes(
        &self,
        root: &Path,
        children: &[ChildWorktree]
    ) -> Result<bool>
    {
        // Leave out child worktrees, untracked where nothing ignores them
        let excluded = children
            .iter()
            .map(|child| format!(":(exclude,literal){}", child.repo.path));

        // Run git status
        let status = self.stdout(
            root,
            ["status", "--porcelain", "--", "."]
                .into_iter()
                .map(str::to_owned)
                .chain(excluded)
        )?;
        Ok(!status.is_empty())
    }

    /// Lists the worktrees of the repo at `path`, its main one first.
    fn worktree_list(&self, path: &Path) -> Result<Vec<ListedWorktree>>
    {
        // Run git worktree list
        let output =
            self.output(path, ["worktree", "list", "--porcelain", "-z"])?;
        if !output.status.success()
        {
            bail!(
                "fatal: failed to list worktrees of '{}': {}",
                path.display(),
                Streams::StderrThenStdout
                    .first_line(&output, "git worktree list failed")
            );
        }

        // Parse its records
        parse_worktree_list(&output.stdout).with_context(|| {
            format!(
                "fatal: malformed worktree list for '{}'",
                git_style_path(path)
            )
        })
    }
}

/// A worktree subcommand with `force` force flags.
fn forced(subcommand: &str, force: u8) -> impl Iterator<Item = OsString>
{
    [OsString::from(subcommand)]
        .into_iter()
        .chain((0..force).map(|_| OsString::from("-f")))
}

/// Parses NUL-separated `git worktree list --porcelain -z` output, in which
/// an empty field ends each record.
fn parse_worktree_list(output: &[u8]) -> Result<Vec<ListedWorktree>>
{
    let mut worktrees = Vec::new();
    let mut record = WorktreeRecord::default();

    for field in output.split(|byte| *byte == 0)
    {
        // Finish the record at its end
        if field.is_empty()
        {
            if record != WorktreeRecord::default()
            {
                worktrees.push(std::mem::take(&mut record).finish()?);
            }
            continue;
        }

        // Read an attribute: a label, and for some a value
        let field = String::from_utf8_lossy(field);
        let (label, value) = field.split_once(' ').unwrap_or((&field, ""));
        match label
        {
            "worktree" => record.path = Some(PathBuf::from(value)),
            "HEAD" => record.head = Some(value.to_owned()),
            "branch" =>
                record.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned()
                ),
            "bare" => record.bare = true,
            "locked" => record.locked = true,
            _ =>
            {}
        }
    }

    Ok(worktrees)
}

#[derive(Default, Eq, PartialEq)]
struct WorktreeRecord
{
    path: Option<PathBuf>,
    head: Option<String>,
    branch: Option<String>,
    bare: bool,
    locked: bool
}

impl WorktreeRecord
{
    fn finish(self) -> Result<ListedWorktree>
    {
        // Require a path, and a head unless the repo is bare
        let path = self.path.context("missing worktree path")?;
        let head = match self.head
        {
            Some(head) => Some(Head::from_worktree_record(self.branch, &head)),
            None if self.bare => None,
            None => bail!("missing HEAD")
        };

        Ok(ListedWorktree { path, head, locked: self.locked })
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    // The lifecycle runs against real repositories in tests/worktree.rs:
    // what it depends on is how git treats worktrees inside worktrees.

    #[test]
    fn parses_every_kind_of_worktree_record()
    {
        // Act
        let worktrees = parse_worktree_list(
            b"worktree /bare\0bare\0\0\
              worktree /wt\0HEAD 0123456789\0branch refs/heads/a/b\0\0\
              worktree /with space\0HEAD 0123456789\0detached\0\
              locked on a stick\0prunable gone\0\0"
        )
        .unwrap();

        // Assert
        assert_eq!(worktrees, [
            ListedWorktree {
                path: PathBuf::from("/bare"),
                head: None,
                locked: false
            },
            ListedWorktree {
                path: PathBuf::from("/wt"),
                head: Some(Head::Branch("a/b".to_owned())),
                locked: false
            },
            ListedWorktree {
                path: PathBuf::from("/with space"),
                head: Some(Head::Detached("01234567".to_owned())),
                locked: true
            }
        ]);
    }

    #[test]
    fn rejects_a_malformed_worktree_record()
    {
        for (output, message) in [
            (b"worktree /wt\0\0".as_slice(), "missing HEAD"),
            (b"HEAD 0123\0\0", "missing worktree path")
        ]
        {
            // Act
            let err = parse_worktree_list(output).unwrap_err();

            // Assert
            assert_eq!(err.to_string(), message);
        }
    }

    #[test]
    fn compares_paths_that_no_longer_exist()
    {
        // Arrange
        let tmp = tempfile::tempdir().unwrap();
        let canonical = tmp.path().canonicalize().unwrap();

        // Act + Assert
        for name in ["", "gone", "gone/child"]
        {
            assert_eq!(
                comparable_path(&tmp.path().join("x/..").join(name)),
                canonical.join(name).clean()
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn compares_missing_paths_through_a_symlink()
    {
        // Arrange
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        let link = tmp.path().join("link");
        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        // Act + Assert
        assert_eq!(
            comparable_path(&link.join("gone/child")),
            comparable_path(&real.join("gone/child"))
        );
    }
}
