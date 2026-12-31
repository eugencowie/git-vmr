mod declaring;
mod routing;

use crate::git::{Git, GitCommandResult, succeeded};
use crate::render::{self, Rendered};
use crate::vmr::{
    Classification, Declaration, IgnoreFiles, Manifest, Membership, Place, Vmr
};
pub use crate::vmr::{Repo, RepoKind};
use anyhow::{Result, anyhow};
use rayon::prelude::*;
use routing::Router;
pub use routing::{AggregatePolicy, Scope};
use std::path::{Path, PathBuf};

/// A VMR opened by one command: the working dir it was opened from and its
/// member repos at that moment, held fixed for the duration of the command,
/// plus the means to run git across them. The disk can change mid-command;
/// the workspace cannot, except by declaring and undeclaring, which consume
/// it.
pub struct Workspace<'a>
{
    git: &'a Git,
    vmr: Vmr,
    membership: Membership,
    warnings: Vec<String>,
    working_dir: PathBuf
}

impl<'a> Workspace<'a>
{
    /// Opens the VMR that owns `working_dir`, snapshotting its member repos
    /// and noting load warnings.
    pub fn open(git: &'a Git, working_dir: &Path) -> Result<Workspace<'a>>
    {
        // Discover VMR and snapshot its membership
        let vmr = Vmr::find(working_dir)?;
        let (membership, warnings) = snapshot(git, &vmr)?;

        Ok(Self {
            git,
            vmr,
            membership,
            warnings,
            working_dir: working_dir.to_path_buf()
        })
    }

    /// Warnings raised while opening the workspace.
    pub fn warnings(&self) -> &[String]
    {
        &self.warnings
    }

    /// The VMR root directory.
    pub fn root(&self) -> &Path
    {
        self.vmr.path()
    }

    /// The git module, for commands that sequence their own operations.
    pub fn git(&self) -> &Git
    {
        self.git
    }

    /// The snapshotted member repos, in order.
    pub fn members(&self) -> &[Repo]
    {
        self.membership.members()
    }

    /// The snapshotted child repos, sorted by path.
    pub fn children(&self) -> &[Repo]
    {
        self.membership.children()
    }

    /// The names of the Git repositories at the VMR root that the manifest
    /// does not declare, sorted.
    pub fn undeclared(&self) -> &[String]
    {
        self.membership.undeclared()
    }

    /// Where a child repo that another VMR root declares belongs at this one.
    pub fn place(&self, declaration: &Declaration) -> Place
    {
        self.membership.place(declaration)
    }

    /// Those of `paths`, directories at the VMR root, that the root repo does
    /// not ignore.
    pub fn unignored<'p>(
        &self,
        paths: impl Iterator<Item = &'p str>
    ) -> Result<Vec<&'p str>>
    {
        IgnoreFiles::read(self.root())?.unignored(self.git, paths)
    }

    /// Warnings about the declared repos that are not cloned. Not load
    /// warnings: leaving a repo out is a choice, so only the commands that
    /// show or change the membership mention it.
    pub fn missing_warnings(&self) -> Vec<String>
    {
        missing_warnings(&self.membership)
    }

    /// Runs a git operation in every member repo in parallel, then renders
    /// the aggregated outcomes.
    pub fn run<F>(&self, op: F) -> Result<Rendered>
    where F: Fn(&Git, &Repo) -> GitCommandResult + Sync
    {
        self.run_in(self.membership.members(), op)
    }

    /// Runs a git operation that can change the manifest: in the root repo,
    /// then in parallel in the child repos its manifest declares afterwards.
    /// Renders the aggregated outcomes. If the root repo ends up without a
    /// usable manifest, no child repo is touched, and `undo` is suggested as
    /// the git command that takes the root repo back.
    pub fn run_root_first<F>(&self, undo: &str, op: F) -> Result<Rendered>
    where F: Fn(&Git, &Repo) -> GitCommandResult + Sync
    {
        // Run it in the root repo
        let root = &self.members()[0];
        let root_outcome = op(self.git, root);
        let moved = succeeded(&root_outcome);

        // Read the resulting membership, stopping if there is none
        let reread = Vmr::at(self.root()).and_then(|vmr| {
            let vmr = vmr.ok_or_else(|| {
                anyhow!("fatal: the root repo now has no .gitvmr manifest")
            })?;
            snapshot(self.git, &vmr)
        });
        let (membership, warnings) = match reread
        {
            Ok(reread) => reread,
            Err(error) =>
            {
                // An operation that stopped partway is undone by aborting it
                let undo = if moved
                {
                    Some(undo)
                }
                else
                {
                    self.git.abort_command(self.root())
                };
                let hint = undo.map_or_else(String::new, |undo| {
                    format!("\nhint: use '{undo}' in the root repo to go back")
                });
                return render::after(
                    render::outcomes(vec![root_outcome], [root.path.as_str()]),
                    Err(anyhow!("{error:#}\nno child repo was changed{hint}"))
                );
            }
        };

        // Run it in the child repos
        let children = membership.children();
        let outcomes = std::iter::once(root_outcome)
            .chain(
                children
                    .par_iter()
                    .map(|repo| op(self.git, repo))
                    .collect::<Vec<_>>()
            )
            .collect();
        let result = render::outcomes(
            outcomes,
            membership.members().iter().map(|repo| repo.path.as_str())
        );

        // Warn about what changed in the manifest
        let mut warnings = warnings
            .into_iter()
            .filter(|warning| !self.warnings.contains(warning))
            .collect::<Vec<_>>();
        if membership.missing() != self.membership.missing()
        {
            warnings.extend(missing_warnings(&membership));
        }
        render::after(Ok(render::warnings(&warnings)), result)
    }

    /// Runs a git operation in an explicit subset of member repos in
    /// parallel, then renders the aggregated outcomes.
    pub fn run_in<F>(&self, repos: &[Repo], op: F) -> Result<Rendered>
    where F: Fn(&Git, &Repo) -> GitCommandResult + Sync
    {
        render::outcomes(
            repos.par_iter().map(|repo| op(self.git, repo)).collect::<Vec<_>>(),
            repos.iter().map(|repo| repo.path.as_str())
        )
    }

    /// Routes the scope to its owning member repos, runs a git operation in
    /// each in parallel, then renders the aggregated outcomes.
    pub fn run_routed<F>(&self, scope: Scope, op: F) -> Result<Rendered>
    where F: Fn(&Git, &Repo, &[PathBuf]) -> GitCommandResult + Sync
    {
        let routed =
            self.router().route(scope)?.into_iter().collect::<Vec<_>>();

        render::outcomes(
            routed
                .par_iter()
                .map(|(repo, repo_paths)| op(self.git, repo, repo_paths))
                .collect::<Vec<_>>(),
            routed.iter().map(|(repo, _)| repo.path.as_str())
        )
    }

    /// Gathers a value from every member repo in parallel, in repo order,
    /// without reporting.
    pub fn map<T, F>(&self, op: F) -> Result<Vec<T>>
    where
        F: Fn(&Git, &Repo) -> Result<T> + Sync,
        T: Send
    {
        self.map_in(self.membership.members(), op)
    }

    /// Gathers a value from an explicit subset of member repos in parallel,
    /// in the subset's order, without reporting.
    pub fn map_in<T, F>(&self, repos: &[Repo], op: F) -> Result<Vec<T>>
    where
        F: Fn(&Git, &Repo) -> Result<T> + Sync,
        T: Send
    {
        repos.par_iter().map(|repo| op(self.git, repo)).collect()
    }

    /// Routes the scope to its owning member repos and gathers a value from
    /// each in parallel, in repo order, without reporting — for commands
    /// that assemble their own output from per-repo results.
    pub fn map_routed<T, F>(
        &self,
        scope: Scope,
        op: F
    ) -> Result<Vec<(Repo, T)>>
    where
        F: Fn(&Git, &Repo, &[PathBuf]) -> T + Sync,
        T: Send
    {
        let routed =
            self.router().route(scope)?.into_iter().collect::<Vec<_>>();

        Ok(routed
            .into_par_iter()
            .map(|(repo, repo_paths)| {
                let value = op(self.git, &repo, &repo_paths);
                (repo, value)
            })
            .collect())
    }

    /// The member repos the scope routes to, failing as running in it would.
    pub fn routed(&self, scope: Scope) -> Result<Vec<Repo>>
    {
        Ok(self.router().route(scope)?.into_keys().collect())
    }

    /// Classifies a user-supplied path by what owns it, for commands that
    /// treat an undeclared repo as more than an error.
    pub fn classify(&self, path: &Path) -> Result<Classification<'_>>
    {
        self.router().classify_path(path)
    }

    /// The path of the child repo, cloned or not, whose root directory a
    /// user-supplied path names.
    pub fn child_root(&self, path: &Path) -> Option<&str>
    {
        self.router().child_root(path)
    }

    /// Routes a single operand to its owning member repo. Single-operand
    /// routing always denies the aggregate path: one operand cannot expand
    /// to many member repos.
    ///
    /// A deliberate pass-through, like `target`: slices must not construct
    /// a `Router` or know it exists.
    pub fn route_single(&self, path: &Path) -> Result<(Repo, PathBuf)>
    {
        self.router().route_single(path)
    }

    /// Resolves a user-supplied path against the working dir the workspace
    /// was opened from and normalizes it lexically — the only form in
    /// which user paths reach the filesystem or routing.
    pub fn target(&self, path: &Path) -> PathBuf
    {
        self.router().target(path)
    }

    fn router(&self) -> Router<'_>
    {
        Router::new(&self.membership, &self.working_dir)
    }
}

impl Git
{
    /// The git command that aborts the merge or rebase the repo at `path` is
    /// in the middle of, if it is in one.
    fn abort_command(&self, path: &Path) -> Option<&'static str>
    {
        [
            ("MERGE_HEAD", "git merge --abort"),
            ("REBASE_HEAD", "git rebase --abort")
        ]
        .into_iter()
        .find(|(head, _)| self.ref_exists(path, head).unwrap_or(false))
        .map(|(_, command)| command)
    }
}

/// Reads the manifest of `vmr` and the membership it declares, noting load
/// warnings.
fn snapshot(git: &Git, vmr: &Vmr) -> Result<(Membership, Vec<String>)>
{
    let manifest = vmr.manifest(git)?;
    let membership = Membership::read(vmr.path(), &manifest)?;
    Ok((membership, load_warnings(git, vmr.path(), &manifest)))
}

/// Warnings about the declared repos in `membership` that are not cloned.
fn missing_warnings(membership: &Membership) -> Vec<String>
{
    // Set apart those with no URL to clone them from
    let mut warnings = Vec::new();
    let (cloneable, without_url): (Vec<_>, Vec<_>) = membership
        .missing()
        .iter()
        .partition(|declaration| declaration.url.is_some());
    for (missing, advice) in [
        (cloneable, "run 'git vmr clone' to clone them"),
        (without_url, "there is no URL to clone them from")
    ]
    {
        if !missing.is_empty()
        {
            let paths =
                missing.iter().map(|declaration| declaration.path.as_str());
            warnings.push(format!(
                "{} declared in .gitvmr but not cloned; {advice}",
                quoted_list(paths)
            ));
        }
    }

    warnings
}

/// The load warnings for a workspace: what its manifest warns about, and the
/// declared repos the root repo does not ignore. Neither fails the command,
/// and nor does failing to check.
fn load_warnings(git: &Git, root: &Path, manifest: &Manifest) -> Vec<String>
{
    // Take the manifest's own warnings
    let mut warnings = manifest.warnings().to_vec();

    // Warn about declared repos the root repo does not ignore
    let declared = manifest
        .declarations()
        .iter()
        .map(|declaration| declaration.path.as_str());
    match IgnoreFiles::read(root)
        .and_then(|files| files.unignored(git, declared))
    {
        Ok(unignored) => warnings.extend(unignored.into_iter().map(|path| {
            format!(
                "'{path}' is not ignored by the root repo; add '{}' to \
                 .gitignore",
                IgnoreFiles::line(path)
            )
        })),
        Err(error) => warnings.push(format!("{error:#}"))
    }

    warnings
}

/// Paths as a quoted, comma-separated list.
fn quoted_list<'p>(paths: impl Iterator<Item = &'p str>) -> String
{
    paths.map(|path| format!("'{path}'")).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::git::{
        GitOutput, ScriptedFake, failure_message, quiet_success, stderr
    };
    use crate::test_support::{root_repo, vmr_fixture};
    use std::fs;
    use std::sync::Arc;

    // The run helpers take any per-repo operation; these tests script a
    // stand-in git invocation rather than borrowing a command's operation.
    fn outcome(repo: &Repo, output: GitOutput) -> GitCommandResult
    {
        Ok(
            if output.status.success()
            {
                quiet_success()
            }
            else
            {
                failure_message(&repo.path, stderr(&output))
            }
        )
    }

    #[test]
    fn missing_warnings_name_the_declared_repos_that_are_not_cloned()
    {
        // Arrange: `docs` exists but is not a Git repository
        let tmp = tempfile::tempdir().unwrap();
        let declared = ["api", "backend", "docs"];
        root_repo(tmp.path(), &declared, &declared);
        fs::create_dir_all(tmp.path().join("backend/.git")).unwrap();
        fs::create_dir_all(tmp.path().join("docs")).unwrap();
        let git = Git::with(ScriptedFake::new());

        // Act
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Assert
        assert_eq!(
            workspace
                .children()
                .iter()
                .map(|repo| repo.path.as_str())
                .collect::<Vec<_>>(),
            ["backend"]
        );
        assert!(workspace.warnings().is_empty());
        assert_eq!(workspace.missing_warnings(), [
            "'api', 'docs' declared in .gitvmr but not cloned; run 'git vmr \
             clone' to clone them"
        ]);
    }

    #[test]
    fn open_asks_git_only_about_children_without_an_ignore_line()
    {
        // Arrange: `frontend` is ignored by a hand-written pattern
        let tmp = vmr_fixture();
        fs::write(tmp.path().join(".gitignore"), "/backend/\n/*/\n").unwrap();
        let fake = Arc::new(ScriptedFake::new().on(
            ["check-ignore", "-z", "--stdin"],
            0,
            "frontend/\0",
            ""
        ));
        let git = Git::with(Arc::clone(&fake));

        // Act
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Assert
        assert!(workspace.warnings().is_empty());
        assert_eq!(fake.calls().len(), 1);
        assert_eq!(fake.calls()[0].path, tmp.path());
        assert_eq!(fake.calls()[0].stdin, b"frontend/\0");
    }

    #[test]
    fn open_warns_about_declared_repos_that_are_not_ignored()
    {
        // Arrange
        let tmp = vmr_fixture();
        fs::remove_file(tmp.path().join(".gitignore")).unwrap();
        let git = Git::with(ScriptedFake::new().on(
            ["check-ignore", "-z", "--stdin"],
            1,
            "",
            ""
        ));

        // Act
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Assert
        assert_eq!(workspace.warnings(), [
            "'backend' is not ignored by the root repo; add '/backend/' to \
             .gitignore",
            "'frontend' is not ignored by the root repo; add '/frontend/' to \
             .gitignore"
        ]);
    }

    #[test]
    fn open_fails_on_an_invalid_manifest()
    {
        // Arrange
        let tmp = vmr_fixture();
        fs::write(tmp.path().join(".gitvmr"), "[repo.x]\npath = \"x/y\"\n")
            .unwrap();
        let git = Git::with(ScriptedFake::new().on(
            ["ls-files", "--unmerged", "--", ".gitvmr"],
            0,
            "",
            ""
        ));

        // Act
        let Err(err) = Workspace::open(&git, tmp.path())
        else
        {
            panic!("expected an invalid manifest to fail opening");
        };

        // Assert
        let message = format!("{err:#}");
        assert!(message.starts_with("fatal: invalid manifest"), "{message}");
    }

    #[test]
    fn open_warns_about_unknown_manifest_keys()
    {
        // Arrange
        let tmp = vmr_fixture();
        fs::write(
            tmp.path().join(".gitvmr"),
            "version = 2\n[repo.backend]\npath = \"backend\"\nulr = \"u\"\n"
        )
        .unwrap();
        let git = Git::with(ScriptedFake::new());

        // Act
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Assert
        assert_eq!(workspace.warnings(), [
            "ignoring unknown key 'version' in .gitvmr",
            "ignoring unknown key 'repo.backend.ulr' in .gitvmr"
        ]);
    }

    #[test]
    fn routing_into_a_repo_that_is_not_cloned_fails()
    {
        // Arrange
        let tmp = vmr_fixture();
        root_repo(tmp.path(), &["api", "backend", "frontend"], &[
            "api", "backend", "frontend"
        ]);
        let git = Git::with(ScriptedFake::new());
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Act
        let err = workspace.route_single(Path::new("api/src")).unwrap_err();

        // Assert
        assert!(format!("{err:#}").contains("'api' is not cloned"), "{err:#}");
    }

    #[test]
    fn open_snapshots_child_repos_at_the_vmr_root()
    {
        // Arrange
        let tmp = vmr_fixture();
        let git = Git::subprocess();

        // Act
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Assert
        assert_eq!(workspace.root(), tmp.path());
        assert!(workspace.warnings().is_empty());
        assert_eq!(
            workspace
                .children()
                .iter()
                .map(|repo| repo.path.as_str())
                .collect::<Vec<_>>(),
            vec!["backend", "frontend"]
        );
    }

    #[test]
    fn run_invokes_operation_in_every_member_repo()
    {
        // Arrange
        let tmp = vmr_fixture();
        let fake = Arc::new(ScriptedFake::new().on(["fetch"], 0, "", ""));
        let git = Git::with(Arc::clone(&fake));
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Act
        let result = workspace.run(|git, repo| {
            outcome(repo, git.output(&repo.absolute_path, ["fetch"])?)
        });

        // Assert
        assert!(result.is_ok());
        let mut paths = fake
            .calls()
            .into_iter()
            .map(|invocation| invocation.path)
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(paths, vec![
            tmp.path().to_path_buf(),
            tmp.path().join("backend"),
            tmp.path().join("frontend")
        ]);
    }

    #[test]
    fn run_reports_grouped_failures_as_the_command_error()
    {
        // Arrange
        let tmp = vmr_fixture();
        let fake =
            ScriptedFake::new().on(["merge", "topic"], 1, "", "merge failed");
        let git = Git::with(fake);
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Act
        let err = workspace
            .run(|git, repo| {
                outcome(
                    repo,
                    git.output(&repo.absolute_path, ["merge", "topic"])?
                )
            })
            .unwrap_err();

        // Assert: the shared failure groups to one line, and the repo list
        // is omitted because it covers every repo in scope.
        assert_eq!(err.to_string(), "merge failed");
    }

    #[test]
    fn run_in_only_touches_the_given_subset()
    {
        // Arrange
        let tmp = vmr_fixture();
        let fake = Arc::new(ScriptedFake::new().on(
            ["commit", "-m", "msg"],
            0,
            "",
            ""
        ));
        let git = Git::with(Arc::clone(&fake));
        let workspace = Workspace::open(&git, tmp.path()).unwrap();
        let subset = vec![workspace.members()[1].clone()];

        // Act
        workspace
            .run_in(&subset, |git, repo| {
                outcome(
                    repo,
                    git.output(&repo.absolute_path, ["commit", "-m", "msg"])?
                )
            })
            .unwrap();

        // Assert
        assert_eq!(
            fake.calls()
                .into_iter()
                .map(|invocation| invocation.path)
                .collect::<Vec<_>>(),
            vec![tmp.path().join("backend")]
        );
    }

    #[test]
    fn run_routed_expands_entire_vmr_scope_to_every_member_repo()
    {
        // Arrange
        let tmp = vmr_fixture();
        let fake = Arc::new(ScriptedFake::new().on(
            ["add", "--all", "--", "."],
            0,
            "",
            ""
        ));
        let git = Git::with(Arc::clone(&fake));
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Act
        workspace
            .run_routed(Scope::EntireVmr, |git, repo, paths| {
                outcome(
                    repo,
                    git.path_output(
                        &repo.absolute_path,
                        ["add", "--all", "--"],
                        paths
                    )?
                )
            })
            .unwrap();

        // Assert
        let mut paths = fake
            .calls()
            .into_iter()
            .map(|invocation| invocation.path)
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(paths, vec![
            tmp.path().to_path_buf(),
            tmp.path().join("backend"),
            tmp.path().join("frontend")
        ]);
    }

    #[test]
    fn run_routed_only_touches_owning_member_repos()
    {
        // Arrange
        let tmp = vmr_fixture();
        let fake = Arc::new(ScriptedFake::new().on(
            ["add", "--", "src/main.rs"],
            0,
            "",
            ""
        ));
        let git = Git::with(Arc::clone(&fake));
        let workspace = Workspace::open(&git, tmp.path()).unwrap();
        let scope = Scope::Paths {
            paths: vec![PathBuf::from("backend/src/main.rs")],
            aggregate: AggregatePolicy::Allow
        };

        // Act
        workspace
            .run_routed(scope, |git, repo, paths| {
                outcome(
                    repo,
                    git.path_output(&repo.absolute_path, ["add", "--"], paths)?
                )
            })
            .unwrap();

        // Assert
        assert_eq!(
            fake.calls()
                .into_iter()
                .map(|invocation| invocation.path)
                .collect::<Vec<_>>(),
            vec![tmp.path().join("backend")]
        );
    }

    #[test]
    fn map_gathers_values_in_repo_order()
    {
        // Arrange
        let tmp = vmr_fixture();
        let git = Git::subprocess();
        let workspace = Workspace::open(&git, tmp.path()).unwrap();

        // Act
        let paths = workspace.map(|_git, repo| Ok(repo.path.clone())).unwrap();

        // Assert
        assert_eq!(paths, vec![".", "backend", "frontend"]);
    }
}
