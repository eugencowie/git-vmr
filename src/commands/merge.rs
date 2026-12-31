use crate::cli::CliContext;
use crate::render::Rendered;
use crate::workspace::Workspace;
use anyhow::Result;

pub fn run(
    workspace: &Workspace,
    _context: &CliContext,
    args: &MergeArgs
) -> Result<Rendered>
{
    // Merge in each member repo
    workspace.run_root_first("git reset --keep ORIG_HEAD", |git, repo| {
        git.merge(repo, args)
    })
}

use crate::git::report::{
    FailureReport, OnEmpty, Streams, SuccessReport, command_result
};
use crate::git::{Git, GitCommandResult};
use crate::vmr::Repo;

/// Join two or more development histories together
#[derive(clap::Args)]
pub struct MergeArgs
{
    /// Commits, usually other branch heads, to merge into our branch
    #[arg(required = true, value_name = "commit")]
    pub commit_ish: String
}

impl Git
{
    fn merge(&self, repo: &Repo, args: &MergeArgs) -> GitCommandResult
    {
        let output = self
            .output(&repo.absolute_path, ["merge", args.commit_ish.as_str()])?;

        command_result(
            repo,
            &output,
            SuccessReport::line(
                Streams::StdoutOnly,
                OnEmpty::Text("git merge succeeded")
            ),
            FailureReport::line(Streams::StderrThenStdout, "git merge failed")
        )
    }
}
