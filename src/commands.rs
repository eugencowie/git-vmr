mod add;
mod branch;
mod clone;
mod commit;
mod diff;
mod fetch;
mod foreach;
mod init;
mod merge;
mod mv;
mod pull;
mod push;
mod rebase;
mod reset;
mod restore;
mod rm;
mod status;
mod switch;
mod tag;
mod worktree;

use crate::cli::CliContext;
use crate::render::Rendered;
use crate::workspace::Workspace;
pub use add::AddArgs;
use anyhow::Result;
pub use branch::BranchArgs;
use clap::Subcommand;
pub use clone::CloneArgs;
pub use commit::CommitArgs;
pub use diff::DiffArgs;
pub use fetch::FetchArgs;
pub use foreach::ForeachArgs;
use init::InitArgs;
pub use merge::MergeArgs;
pub use mv::MvArgs;
pub use pull::PullArgs;
pub use push::PushArgs;
pub use rebase::RebaseArgs;
pub use reset::ResetArgs;
pub use restore::RestoreArgs;
pub use rm::RmArgs;
use std::io::Write;
pub use switch::SwitchArgs;
pub use tag::TagArgs;
pub use worktree::WorktreeCommand;

#[derive(Subcommand)]
pub enum Command
{
    // Clone and init build a VMR rather than open one
    Clone(CloneArgs),
    Init(InitArgs),

    // Every other command is a workspace command
    #[command(flatten)]
    Workspace(WorkspaceCommand)
}

// A workspace command runs inside an opened workspace: the VMR is discovered
// and its member repos snapshotted before the command sees anything. Not a doc
// comment — clap would surface it as the application's help text.
#[derive(Subcommand)]
pub enum WorkspaceCommand
{
    Add(AddArgs),
    Mv(MvArgs),
    Restore(RestoreArgs),
    Rm(RmArgs),

    /// Show the working tree status
    Status,

    Diff(DiffArgs),

    Branch(BranchArgs),
    Commit(CommitArgs),
    Merge(MergeArgs),
    Rebase(RebaseArgs),
    Reset(ResetArgs),
    Switch(SwitchArgs),
    Tag(TagArgs),
    Fetch(FetchArgs),
    Pull(PullArgs),
    Push(PushArgs),

    /// Manage multiple working trees
    Worktree
    {
        #[command(subcommand)]
        command: Option<WorktreeCommand>
    },

    Foreach(ForeachArgs)
}

impl Command
{
    /// Runs the command. A workspace command first opens the workspace,
    /// reporting its load warnings to `stderr` before the command sees
    /// anything.
    pub fn run(
        &self,
        context: &CliContext,
        stderr: &mut impl Write
    ) -> Result<Rendered>
    {
        match self
        {
            Command::Clone(args) => clone::run(context, args),

            Command::Init(args) => init::run(context, args),

            Command::Workspace(command) =>
            {
                // Open workspace
                let workspace =
                    Workspace::open(&context.git, &context.working_dir)?;

                // Report workspace load warnings without failing the command
                for warning in workspace.warnings()
                {
                    let _ = writeln!(stderr, "warning: {warning}");
                }

                // Run command
                command.run(workspace, context)
            }
        }
    }
}

impl WorkspaceCommand
{
    fn run(
        &self,
        workspace: Workspace,
        context: &CliContext
    ) -> Result<Rendered>
    {
        // Add and rm take the workspace, since they can change its membership
        let opened = &workspace;
        match self
        {
            WorkspaceCommand::Add(args) => add::run(workspace, context, args),

            WorkspaceCommand::Mv(args) => mv::run(opened, context, args),

            WorkspaceCommand::Restore(args) =>
                restore::run(opened, context, args),

            WorkspaceCommand::Rm(args) => rm::run(workspace, context, args),

            WorkspaceCommand::Status => status::run(opened, context),

            WorkspaceCommand::Diff(args) => diff::run(opened, context, args),

            WorkspaceCommand::Branch(args) =>
                branch::run(opened, context, args),

            WorkspaceCommand::Commit(args) =>
                commit::run(opened, context, args),

            WorkspaceCommand::Merge(args) => merge::run(opened, context, args),

            WorkspaceCommand::Rebase(args) =>
                rebase::run(opened, context, args),

            WorkspaceCommand::Reset(args) => reset::run(opened, context, args),

            WorkspaceCommand::Switch(args) =>
                switch::run(opened, context, args),

            WorkspaceCommand::Tag(args) => tag::run(opened, context, args),

            WorkspaceCommand::Fetch(args) => fetch::run(opened, context, args),

            WorkspaceCommand::Pull(args) => pull::run(opened, context, args),

            WorkspaceCommand::Push(args) => push::run(opened, context, args),

            WorkspaceCommand::Worktree { command } =>
                worktree::run(opened, context, command),

            WorkspaceCommand::Foreach(args) =>
                foreach::run(opened, context, args),
        }
    }
}
