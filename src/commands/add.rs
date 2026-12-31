use crate::cli::CliContext;
use crate::render::{self, Rendered};
use crate::vmr::{Candidate, Classification, Declaration, TRACKED};
use crate::workspace::{AggregatePolicy, RepoKind, Scope, Workspace};
use anyhow::{Result, bail};
use std::collections::BTreeSet;

pub fn run(
    workspace: Workspace,
    _context: &CliContext,
    args: &AddArgs
) -> Result<Rendered>
{
    // `add -A` with no paths stages the entire VMR
    let scope = if args.paths.is_empty() && args.options.all
    {
        Scope::EntireVmr
    }
    else
    {
        Scope::Paths {
            paths: args.paths.to_vec(),
            aggregate: AggregatePolicy::Allow
        }
    };

    // Declare the undeclared repos the scope covers
    let plan = DeclarePlan::build(&workspace, args)?;
    let workspace = workspace.declare(&plan.declarations)?;

    // Report the declarations even if staging fails: they stand
    let result = stage(&workspace, scope, &plan, &args.options);
    render::after(Ok(plan.report), result)
}

/// Stages routed paths in each owning member repo, keeping other repos out of
/// the root repo.
fn stage(
    workspace: &Workspace,
    scope: Scope,
    plan: &DeclarePlan,
    options: &AddOptions
) -> Result<Rendered>
{
    // Find what to keep out of the root repo when staging all of it
    let excluded = if plan.covers_all
    {
        embeddable(workspace, &plan.left_out, options.force)?
    }
    else
    {
        Vec::new()
    };

    // Stage paths
    workspace.run_routed(scope, |git, repo, repo_paths| {
        git.add(repo, repo_paths, options, &excluded)
    })
}

/// Pathspecs excluding the repos that staging the whole root repo would
/// embed in it: child repos and the undeclared repos `left_out`, unless they
/// are ignored. Forcing stages ignored files too, so it excludes them all;
/// otherwise git rejects a pathspec that names an ignored path.
fn embeddable(
    workspace: &Workspace,
    left_out: &[String],
    force: bool
) -> Result<Vec<OsString>>
{
    // Find the repos that git would not pass over
    let repos = workspace
        .children()
        .iter()
        .map(|repo| repo.path.as_str())
        .chain(left_out.iter().map(String::as_str));
    let embeddable = if force
    {
        repos.collect::<Vec<_>>()
    }
    else
    {
        workspace.unignored(repos)?
    };

    // Exclude them by their exact names
    Ok(embeddable
        .into_iter()
        .map(|path| OsString::from(format!(":(exclude,literal){path}")))
        .collect())
}

/// What `add` does with the undeclared repos its scope covers.
#[derive(Default)]
struct DeclarePlan
{
    /// Whether the scope covers the whole VMR.
    covers_all: bool,
    declarations: Vec<Declaration>,
    /// Undeclared repos to keep out of the root repo, which `git add` would
    /// otherwise embed there.
    left_out: Vec<String>,
    /// Those of `left_out` that would be declared if named.
    declarable: Vec<String>,
    /// The declarations made and the repos skipped.
    report: Rendered
}

impl DeclarePlan
{
    /// Plans every declaration before anything is written, so one bad path
    /// changes nothing.
    fn build(workspace: &Workspace, args: &AddArgs) -> Result<DeclarePlan>
    {
        // Find the undeclared repos named by a path, and whether the scope
        // covers the rest by being the whole VMR
        let mut named = BTreeSet::new();
        let mut covers_all = args.paths.is_empty();
        for path in &args.paths
        {
            match workspace.classify(path)?
            {
                Classification::Undeclared { name, .. } =>
                {
                    named.insert(name.to_owned());
                }
                Classification::Member(repo, path) =>
                    covers_all |=
                        repo.kind == RepoKind::Root && path == Path::new("."),
                Classification::ChildRoot(_) =>
                {}
            }
        }

        // Find those the root repo ignores
        let unignored = workspace
            .unignored(workspace.undeclared().iter().map(String::as_str))?;

        // Plan each one
        let mut plan = DeclarePlan { covers_all, ..DeclarePlan::default() };
        for name in workspace.undeclared()
        {
            let is_ignored = !unignored.contains(&name.as_str());
            if named.contains(name)
            {
                if is_ignored && !args.options.force
                {
                    bail!(
                        "error: '{name}' is ignored and not declared\n\
                         hint: use -f to declare it"
                    );
                }
                plan.declare_named(workspace.candidate(name)?, name)?;
            }
            else if covers_all
            {
                plan.cover(workspace.candidate(name)?, name, is_ignored);
            }
        }

        // Mention those that only have to be named
        if !plan.declarable.is_empty()
        {
            let names = plan.declarable.join("', '");
            let _ = writeln!(
                plan.report.stderr,
                "warning: skipped '{names}': not declared\n\
                 hint: use 'git vmr add <path>' to declare a repo, or add it \
                 to .gitignore"
            );
        }

        Ok(plan)
    }

    /// Declares a repo the user named, or fails.
    fn declare_named(&mut self, candidate: Candidate, name: &str)
    -> Result<()>
    {
        let reason = match candidate
        {
            Candidate::Declarable(declaration) =>
            {
                self.declare(declaration);
                return Ok(());
            }
            Candidate::Tracked => TRACKED.to_owned(),
            Candidate::Undeclarable(reason) => reason
        };
        bail!("error: cannot declare '{name}': {reason}");
    }

    /// Leaves a repo that the scope only covers undeclared: silently if it is
    /// ignored, which is how a repo stays local, otherwise with a warning.
    fn cover(&mut self, candidate: Candidate, name: &str, is_ignored: bool)
    {
        // Keep it out of the root repo unless its files already belong there
        let reason = match candidate
        {
            Candidate::Tracked => TRACKED.to_owned(),
            Candidate::Declarable(_) =>
            {
                self.left_out.push(name.to_owned());
                if !is_ignored
                {
                    self.declarable.push(name.to_owned());
                }
                return;
            }
            Candidate::Undeclarable(reason) =>
            {
                self.left_out.push(name.to_owned());
                reason
            }
        };

        // Warn about leaving it undeclared
        if !is_ignored
        {
            let _ = writeln!(
                self.report.stderr,
                "warning: skipped '{name}': {reason}"
            );
        }
    }

    fn declare(&mut self, declaration: Declaration)
    {
        let _ = writeln!(self.report.stdout, "{}", declaration.announcement());
        self.declarations.push(declaration);
    }
}

use crate::git::report::{FailureReport, SuccessReport, command_result};
use crate::git::{Git, GitCommandResult};
use crate::vmr::Repo;
use std::ffi::OsString;
use std::fmt::{Display, Formatter, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChmodMode
{
    Executable,
    NotExecutable
}

impl ChmodMode
{
    fn as_git_value(self) -> &'static str
    {
        match self
        {
            ChmodMode::Executable => "+x",
            ChmodMode::NotExecutable => "-x"
        }
    }
}

impl Display for ChmodMode
{
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result
    {
        f.write_str(self.as_git_value())
    }
}

impl FromStr for ChmodMode
{
    type Err = String;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err>
    {
        match value
        {
            "+x" => Ok(ChmodMode::Executable),
            "-x" => Ok(ChmodMode::NotExecutable),
            _ => Err("expected +x or -x".to_owned())
        }
    }
}

/// Add file contents to the index
#[derive(clap::Args)]
pub struct AddArgs
{
    #[command(flatten)]
    pub options: AddOptions,

    /// Files to add content from
    #[arg(required_unless_present = "all", num_args = 0.., value_name = "pathspec")]
    pub paths: Vec<PathBuf>
}

#[derive(clap::Args)]
pub struct AddOptions
{
    /// Allow adding otherwise ignored files
    #[arg(short, long)]
    pub force: bool,

    /// Update the index not only where the working tree has a file
    /// matching [pathspec] but also where the index already has an
    /// entry
    #[arg(short = 'A', long)]
    pub all: bool,

    /// Override the executable bit of added files
    #[arg(long, value_name = "(+|-)x")]
    pub chmod: Option<ChmodMode>
}

fn add_args(options: &AddOptions) -> Vec<OsString>
{
    let mut args = vec![OsString::from("add")];

    if options.all
    {
        args.push(OsString::from("--all"));
    }

    if options.force
    {
        args.push(OsString::from("--force"));
    }

    if let Some(chmod) = options.chmod
    {
        args.push(OsString::from(format!("--chmod={chmod}")));
    }

    args.push(OsString::from("--"));
    args
}

impl Git
{
    /// Stages `paths` in `repo`. The root repo, whole, contains every child
    /// repo, so staging it leaves out the pathspecs `excluded`.
    fn add(
        &self,
        repo: &Repo,
        paths: &[PathBuf],
        options: &AddOptions,
        excluded: &[OsString]
    ) -> GitCommandResult
    {
        // Exclude other repos when staging the whole root repo
        let mut args = add_args(options);
        if repo.kind == RepoKind::Root
            && paths.iter().any(|path| path == Path::new("."))
        {
            args.extend_from_slice(excluded);
        }

        // Run git add
        let output = self.path_output(&repo.absolute_path, args, paths)?;

        command_result(
            repo,
            &output,
            SuccessReport::quiet(),
            FailureReport::detailed("add")
        )
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::cli::Cli;
    use crate::commands::{Command, WorkspaceCommand};
    use crate::git::{Git, ScriptedFake};
    use crate::test_support::{cli_context, vmr_fixture};
    use clap::error::ErrorKind;
    use std::path::PathBuf;
    use std::sync::Arc;

    #[test]
    fn add_all_without_paths_stages_the_entire_vmr()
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
        let result = run(workspace, &cli_context(tmp.path()), &AddArgs {
            options: AddOptions { all: true, force: false, chmod: None },
            paths: vec![]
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
    fn explicit_paths_only_stage_in_the_owning_child_repo()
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
        let paths = vec![PathBuf::from("backend/src/main.rs")];

        // Act
        let result = run(workspace, &cli_context(tmp.path()), &AddArgs {
            options: AddOptions { all: false, force: false, chmod: None },
            paths
        });

        // Assert
        assert!(result.is_ok());
        assert_eq!(
            fake.calls()
                .into_iter()
                .map(|invocation| invocation.path)
                .collect::<Vec<_>>(),
            vec![tmp.path().join("backend")]
        );
    }

    #[test]
    fn parses_add_flags()
    {
        // Act
        let cli = Cli::parse_from([
            "git-vmr",
            "add",
            "-A",
            "-f",
            "--chmod=+x",
            "backend/src.rs"
        ])
        .unwrap();

        // Assert
        assert!(matches!(
            cli.command,
            Command::Workspace(WorkspaceCommand::Add(AddArgs {
                options: AddOptions { all: true, force: true, chmod: Some(ChmodMode::Executable) },
                paths
            })) if paths == [PathBuf::from("backend/src.rs")]
        ));
    }

    #[test]
    fn parses_add_long_flags()
    {
        // Act
        let cli = Cli::parse_from([
            "git-vmr",
            "add",
            "--all",
            "--force",
            "--chmod=-x",
            "backend/src.rs"
        ])
        .unwrap();

        // Assert
        assert!(matches!(
            cli.command,
            Command::Workspace(WorkspaceCommand::Add(AddArgs {
                options: AddOptions { all: true, force: true, chmod: Some(ChmodMode::NotExecutable) },
                paths
            })) if paths == [PathBuf::from("backend/src.rs")]
        ));
    }

    #[test]
    fn parses_add_all_without_pathspecs()
    {
        // Act
        let cli = Cli::parse_from(["git-vmr", "add", "-A"]).unwrap();

        // Assert
        assert!(matches!(
            cli.command,
            Command::Workspace(WorkspaceCommand::Add(AddArgs {
                options: AddOptions { all: true, force: false, chmod: None },
                paths
            })) if paths.is_empty()
        ));
    }

    #[test]
    fn rejects_add_without_pathspecs_or_all()
    {
        // Act
        let err = match Cli::parse_from(["git-vmr", "add"])
        {
            Ok(_) => panic!("expected add without pathspecs or all to fail"),
            Err(err) => err
        };

        // Assert
        assert_eq!(err.kind(), ErrorKind::MissingRequiredArgument);
    }

    #[test]
    fn rejects_add_invalid_chmod()
    {
        // Act
        let err = match Cli::parse_from([
            "git-vmr",
            "add",
            "--chmod=bad",
            "backend/src.rs"
        ])
        {
            Ok(_) => panic!("expected invalid chmod to fail"),
            Err(err) => err
        };

        // Assert
        assert_eq!(err.kind(), ErrorKind::ValueValidation);
    }
}
