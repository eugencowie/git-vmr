use crate::git::report::{
    FailureReport, OnEmpty, Streams, SuccessReport, command_result
};
use crate::git::{Git, GitCommandResult, Head, git_path_arg, git_style_path};
use crate::vmr::Repo;
use anyhow::{Context, Result, bail};
use path_clean::PathClean;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// One record of `git worktree list`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedWorktree
{
    pub path: PathBuf,
    /// `None` for a bare repo.
    pub head: Option<Head>,
    pub locked: bool
}

/// The path of the main worktree, or of the repository itself if it is bare.
/// Git lists it first, and always lists it.
pub(crate) fn main_path<'p>(
    worktrees: &'p [ListedWorktree],
    fallback: &'p Path
) -> &'p Path
{
    worktrees.first().map_or(fallback, |main| &main.path)
}

/// Resolves symlinks, and on Windows short (`RUNNER~1`) and verbatim
/// spellings, so a user's path compares equal to the one git reports. A path
/// that no longer exists is resolved as far as its nearest ancestor that does.
pub(crate) fn comparable_path(path: &Path) -> PathBuf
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

// Shared worktree primitives: both the worktree-root lifecycle and cloning
// in a worktree root list and add worktrees, which is what earns these
// methods a place in the git core.
impl Git
{
    /// Adds a worktree of `repo` at `target`, with `options` such as `-b`,
    /// checking out `commit_ish`, or what `repo` has checked out.
    pub(crate) fn worktree_add(
        &self,
        repo: &Repo,
        target: &Path,
        options: &[&str],
        commit_ish: Option<&str>
    ) -> GitCommandResult
    {
        // Build arguments
        let mut args = vec![OsString::from("worktree"), OsString::from("add")];
        args.extend(options.iter().map(OsString::from));
        args.push(git_path_arg(target));
        args.extend(commit_ish.map(OsString::from));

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

    /// Lists the worktrees of the repo at `path`, its main one first.
    pub(crate) fn worktree_list(
        &self,
        path: &Path
    ) -> Result<Vec<ListedWorktree>>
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
    use std::fs;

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
