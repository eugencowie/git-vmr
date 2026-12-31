use crate::git::{Git, RunContext, stderr};
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The root repo's ignore files, as git-vmr reads and writes them. For each
/// child repo, `.gitignore` has an anchored `/<path>/` line, which keeps it
/// out of the root repo, and `.ignore` has a `!/<path>/` line, which keeps it
/// in the results of search tools that read both files, such as ripgrep and
/// fd.
///
/// Not `.git/info/exclude`: that file is shared by every worktree of the
/// root repo while manifests are per branch, so one worktree's ignore lines
/// would be another's too.
pub struct IgnoreFiles
{
    root: PathBuf,
    git: IgnoreFile,
    search: IgnoreFile
}

/// One ignore file, whose git-vmr lines are `/<path>/` after `prefix`.
struct IgnoreFile
{
    name: &'static str,
    prefix: &'static str,
    path: PathBuf,
    /// Bytes, as git reads them: the user's own lines can be in any encoding.
    text: Vec<u8>
}

impl IgnoreFiles
{
    /// The names of the files, relative to the VMR root.
    pub const NAMES: [&'static str; 2] = [".gitignore", ".ignore"];

    /// The ignore files at `root`, each empty if it does not exist.
    pub fn read(root: &Path) -> Result<IgnoreFiles>
    {
        let [git, search] = Self::NAMES;
        Ok(IgnoreFiles {
            root: root.to_path_buf(),
            git: IgnoreFile::read(root, git, "")?,
            search: IgnoreFile::read(root, search, "!")?
        })
    }

    /// The `.gitignore` line that ignores the child repo at `path`, with the
    /// characters that git or a search tool would take for a pattern escaped.
    pub fn line(path: &str) -> String
    {
        let mut line = "/".to_owned();
        for c in path.chars()
        {
            if "*?[]{}".contains(c)
            {
                line.push('\\');
            }
            line.push(c);
        }
        line.push('/');
        line
    }

    /// Adds the lines that the child repos at `paths` lack, keeping the rest
    /// of the files as they are.
    pub fn ignore(mut self, paths: &[&str]) -> Result<()>
    {
        self.git.add(paths)?;
        self.search.add(paths)
    }

    /// Removes the lines of the child repos at `paths`, keeping the rest of
    /// the files as they are. Returns the names of the files that had any.
    pub fn unignore(mut self, paths: &[&str]) -> Result<Vec<&'static str>>
    {
        // Remove them from each file, noting which had any
        let mut changed = Vec::new();
        for file in [&mut self.git, &mut self.search]
        {
            if file.remove(paths)?
            {
                changed.push(file.name);
            }
        }
        Ok(changed)
    }

    /// Those of `paths`, directories at the VMR root, that the root repo does
    /// not ignore. A `.gitignore` line that git-vmr would write settles a
    /// path without spawning git; only the rest go through one `git
    /// check-ignore`, so hand-written patterns still count.
    pub fn unignored<'p>(
        &self,
        git: &Git,
        paths: impl Iterator<Item = &'p str>
    ) -> Result<Vec<&'p str>>
    {
        // Settle paths with a git-vmr ignore line without spawning git
        let unlisted =
            paths.filter(|path| !self.git.has_line(path)).collect::<Vec<_>>();
        if unlisted.is_empty()
        {
            return Ok(unlisted);
        }

        // Ask git about the rest; trailing slashes mark each path as a
        // directory for pattern matching. Only with `--stdin` does git take
        // and give paths as they are, rather than quoting unusual ones
        let stdin = unlisted
            .iter()
            .map(|path| format!("{path}/\0"))
            .collect::<String>();
        let output = git.output_with(
            &self.root,
            ["check-ignore", "-z", "--stdin"],
            RunContext { stdin: stdin.as_bytes(), ..RunContext::default() }
        )?;
        if !matches!(output.status.code(), Some(0 | 1))
        {
            bail!(
                "failed to check which child repos are ignored: {}",
                stderr(&output)
            );
        }

        // Keep the paths git did not report as ignored
        let ignored = output
            .stdout
            .split(|byte| *byte == 0)
            .filter_map(|path| path.strip_suffix(b"/"))
            .collect::<HashSet<_>>();
        Ok(unlisted
            .into_iter()
            .filter(|path| !ignored.contains(path.as_bytes()))
            .collect())
    }
}

impl IgnoreFile
{
    fn read(
        root: &Path,
        name: &'static str,
        prefix: &'static str
    ) -> Result<IgnoreFile>
    {
        // Take a file that does not exist as empty, but no other failure:
        // writing the file back would lose what it holds
        let path = root.join(name);
        let text = match fs::read(&path)
        {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            Err(error) =>
                return Err(error).with_context(|| {
                    format!("fatal: failed to read '{}'", path.display())
                }),
        };

        Ok(IgnoreFile { name, prefix, path, text })
    }

    /// The line for the child repo at `path`.
    fn line(&self, path: &str) -> String
    {
        format!("{}{}", self.prefix, IgnoreFiles::line(path))
    }

    /// Whether the file has the exact line for the child repo at `path`.
    fn has_line(&self, path: &str) -> bool
    {
        let line = self.line(path);
        self.text
            .split(|byte| *byte == b'\n')
            .any(|candidate| candidate.trim_ascii_end() == line.as_bytes())
    }

    /// Whether `line` has the form of a git-vmr line.
    fn is_own(&self, line: &[u8]) -> bool
    {
        line.trim_ascii_end()
            .strip_prefix(self.prefix.as_bytes())
            .and_then(|line| line.strip_prefix(b"/")?.strip_suffix(b"/"))
            .is_some_and(|path| !path.is_empty() && !path.contains(&b'/'))
    }

    /// Adds a line for each of `paths` that lacks one, and writes the file if
    /// any was added. Each goes in its sorted place among the git-vmr lines
    /// that end the file, so that branches that each declare a repo often
    /// merge without a conflict.
    fn add(&mut self, paths: &[&str]) -> Result<()>
    {
        // Find the paths that lack a line
        let missing = paths
            .iter()
            .filter(|path| !self.has_line(path))
            .map(|path| self.line(path))
            .collect::<Vec<_>>();
        if missing.is_empty()
        {
            return Ok(());
        }

        // End an unterminated last line, as the first one ends
        let first = self.text.split_inclusive(|byte| *byte == b'\n').next();
        let ending = match first
        {
            Some(line) if line.ends_with(b"\r\n") => "\r\n",
            Some(_) | None => "\n"
        };
        if !self.text.is_empty() && !self.text.ends_with(b"\n")
        {
            self.text.extend_from_slice(ending.as_bytes());
        }

        // Insert each line among those that end the file
        let mut lines = self
            .text
            .split_inclusive(|byte| *byte == b'\n')
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>();
        for new in missing
        {
            let start = lines
                .iter()
                .rposition(|line| !self.is_own(line))
                .map_or(0, |last| last + 1);
            let place = lines[start..]
                .iter()
                .position(|line| line.trim_ascii_end() > new.as_bytes())
                .map_or(lines.len(), |offset| start + offset);
            lines.insert(place, format!("{new}{ending}").into_bytes());
        }

        // Write the file
        self.text = lines.concat();
        self.write()
    }

    /// Removes the lines for `paths`, and writes the file if any was removed.
    /// Returns whether any was.
    fn remove(&mut self, paths: &[&str]) -> Result<bool>
    {
        // Drop their lines
        let own = paths.iter().map(|path| self.line(path)).collect::<Vec<_>>();
        let kept = self
            .text
            .split_inclusive(|byte| *byte == b'\n')
            .filter(|line| {
                !own.iter().any(|own| own.as_bytes() == line.trim_ascii_end())
            })
            .collect::<Vec<_>>()
            .concat();
        if kept == self.text
        {
            return Ok(false);
        }

        // Write the file
        self.text = kept;
        self.write()?;
        Ok(true)
    }

    fn write(&self) -> Result<()>
    {
        fs::write(&self.path, &self.text).with_context(|| {
            format!("fatal: failed to write '{}'", self.path.display())
        })
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::git::ScriptedFake;
    use std::sync::Arc;

    #[test]
    fn unignoring_removes_only_the_exact_lines()
    {
        // Arrange: a mix of line endings, and patterns that only resemble ours
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".gitignore");
        fs::write(&path, "*.log\r\n/api/\r\n/api/x/\napi/\n/web/\n/api/")
            .unwrap();

        // Act
        let changed =
            IgnoreFiles::read(tmp.path()).unwrap().unignore(&["api"]).unwrap();

        // Assert
        assert_eq!(changed, [".gitignore"]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "*.log\r\n/api/x/\napi/\n/web/\n"
        );
    }

    #[test]
    fn unignoring_an_unlisted_path_writes_nothing()
    {
        // Arrange
        let tmp = tempfile::tempdir().unwrap();

        // Act
        let changed =
            IgnoreFiles::read(tmp.path()).unwrap().unignore(&["api"]).unwrap();

        // Assert
        assert!(changed.is_empty());
        assert!(!tmp.path().join(".gitignore").exists());
        assert!(!tmp.path().join(".ignore").exists());
    }

    #[test]
    fn ignoring_sorts_new_lines_among_those_that_end_the_file()
    {
        // Arrange: `/target/` looks like a git-vmr line, but is not at the end
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".gitignore");
        fs::write(&path, "/target/\n*.log\n/backend/\n/web/").unwrap();

        // Act
        IgnoreFiles::read(tmp.path())
            .unwrap()
            .ignore(&["zed", "api", "docs"])
            .unwrap();

        // Assert
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "/target/\n*.log\n/api/\n/backend/\n/docs/\n/web/\n/zed/\n"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join(".ignore")).unwrap(),
            "!/api/\n!/docs/\n!/zed/\n"
        );
    }

    #[test]
    fn an_unreadable_ignore_file_is_not_taken_for_an_empty_one()
    {
        // Arrange: reading a directory fails, whoever runs the test
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join(".gitignore")).unwrap();

        // Act
        let err = IgnoreFiles::read(tmp.path()).err().unwrap();

        // Assert
        let message = format!("{err:#}");
        assert!(message.starts_with("fatal: failed to read"), "{message}");
    }

    #[test]
    fn unignored_matches_unusual_names_as_git_does()
    {
        // Arrange
        let tmp = tempfile::tempdir().unwrap();
        let fake = Arc::new(ScriptedFake::new().on(
            ["check-ignore", "-z", "--stdin"],
            0,
            "caf\u{e9}/\0",
            ""
        ));
        let git = Git::with(Arc::clone(&fake));

        // Act
        let unignored = IgnoreFiles::read(tmp.path())
            .unwrap()
            .unignored(&git, ["caf\u{e9}", "a b"].into_iter())
            .unwrap();

        // Assert
        assert_eq!(unignored, ["a b"]);
        assert_eq!(fake.calls()[0].stdin, "caf\u{e9}/\0a b/\0".as_bytes());
    }
}
