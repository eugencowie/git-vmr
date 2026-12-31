//! Changing which repos the manifest declares: the first stage of `add` and
//! `rm --cached`, before either fans out over the resulting membership.

use super::Workspace;
use crate::git::{Git, stderr};
use crate::vmr::{Candidate, Declaration, Gitignore, MANIFEST, ManifestEditor};
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::Path;

impl<'a> Workspace<'a>
{
    /// Assesses whether the undeclared repo `name` can be declared.
    pub fn candidate(&self, name: &str) -> Result<Candidate>
    {
        Candidate::assess(self.git, &self.membership, name)
    }

    /// Declares repos that are on disk: writes their manifest entries and
    /// ignore lines, stages both files in the root repo, and moves to the
    /// resulting membership.
    pub fn declare(
        mut self,
        declarations: &[Declaration]
    ) -> Result<Workspace<'a>>
    {
        // Leave the files alone when there is nothing to declare
        if declarations.is_empty()
        {
            return Ok(self);
        }

        // Write manifest entries and ignore lines, and stage them
        self.edit_manifest(|editor| {
            for declaration in declarations
            {
                editor.declare(declaration);
            }
        })?;
        Gitignore::read(self.root()).ignore(
            declarations.iter().map(|declaration| declaration.path.as_str())
        )?;
        self.git.stage_membership(self.root())?;

        // Move to the resulting membership
        self.membership = self.membership.declare(declarations);
        Ok(self)
    }

    /// Undeclares the child repos at `paths`, cloned or not, leaving their
    /// directories alone: removes their manifest entries and ignore lines,
    /// stages both files in the root repo, and moves to the resulting
    /// membership.
    pub fn undeclare(mut self, paths: &[String]) -> Result<Workspace<'a>>
    {
        // Leave the files alone when there is nothing to undeclare
        if paths.is_empty()
        {
            return Ok(self);
        }

        // Remove manifest entries and ignore lines, and stage the removal
        self.edit_manifest(|editor| {
            for path in paths
            {
                editor.undeclare(path);
            }
        })?;
        Gitignore::read(self.root())
            .unignore(paths.iter().map(String::as_str))?;
        self.git.stage_membership(self.root())?;

        // Move to the resulting membership
        self.membership = self.membership.undeclare(paths);
        Ok(self)
    }

    /// Rewrites the manifest with `edit` applied.
    fn edit_manifest(
        &self,
        edit: impl FnOnce(&mut ManifestEditor)
    ) -> Result<()>
    {
        // Read manifest
        let path = self.root().join(MANIFEST);
        let text = fs::read_to_string(&path).with_context(|| {
            format!("fatal: failed to read '{}'", path.display())
        })?;

        // Edit and write it
        let mut editor = ManifestEditor::parse(&text).with_context(|| {
            format!("fatal: invalid manifest '{}'", path.display())
        })?;
        edit(&mut editor);
        fs::write(&path, editor.to_string()).with_context(|| {
            format!("fatal: failed to write '{}'", path.display())
        })
    }
}

impl Git
{
    /// Stages the files that record a VMR's membership in the root repo,
    /// even if it ignores them.
    fn stage_membership(&self, root: &Path) -> Result<()>
    {
        // Leave out a `.gitignore` that does not exist
        let mut args = vec!["add", "--force", "--", MANIFEST];
        if root.join(".gitignore").exists()
        {
            args.push(".gitignore");
        }

        // Run git add
        let output = self.output(root, args)?;
        if !output.status.success()
        {
            bail!(
                "fatal: failed to stage .gitvmr and .gitignore: {}",
                stderr(&output)
            );
        }

        Ok(())
    }
}
