//! Changing which repos the manifest declares: the first stage of `add` and
//! `rm --cached`, before either fans out over the resulting membership.

use super::Workspace;
use crate::git::{Git, stderr};
use crate::vmr::{
    Candidate, Declaration, IgnoreFiles, MANIFEST, ManifestEditor
};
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
    /// ignore lines, stages those files in the root repo, and moves to the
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

        // Refuse to resolve a conflict by staging
        self.require_no_conflict()?;

        // Write manifest entries and ignore lines, and stage them
        self.edit_manifest(|editor| {
            for declaration in declarations
            {
                editor.declare(declaration);
            }
        })?;
        let paths = declarations
            .iter()
            .map(|declaration| declaration.path.as_str())
            .collect::<Vec<_>>();
        IgnoreFiles::read(self.root())?.ignore(&paths)?;
        self.git.stage_membership(self.root(), &IgnoreFiles::NAMES)?;

        // Move to the resulting membership
        self.membership = self.membership.declare(declarations);
        Ok(self)
    }

    /// Undeclares the child repos at `paths`, cloned or not, leaving their
    /// directories alone: removes their manifest entries and ignore lines,
    /// stages those files in the root repo, and moves to the resulting
    /// membership.
    pub fn undeclare(mut self, paths: &[String]) -> Result<Workspace<'a>>
    {
        // Leave the files alone when there is nothing to undeclare
        if paths.is_empty()
        {
            return Ok(self);
        }

        // Refuse to resolve a conflict by staging
        self.require_no_conflict()?;

        // Remove manifest entries and ignore lines, and stage the removal
        self.edit_manifest(|editor| {
            for path in paths
            {
                editor.undeclare(path);
            }
        })?;
        let ignored = paths.iter().map(String::as_str).collect::<Vec<_>>();
        let changed = IgnoreFiles::read(self.root())?.unignore(&ignored)?;
        self.git.stage_membership(self.root(), &changed)?;

        // Move to the resulting membership
        self.membership = self.membership.undeclare(paths);
        Ok(self)
    }

    /// Fails while the manifest or an ignore file has a merge conflict:
    /// staging it would mark the conflict as resolved.
    fn require_no_conflict(&self) -> Result<()>
    {
        for file in [MANIFEST].iter().chain(&IgnoreFiles::NAMES)
        {
            if self.git.has_conflict(self.root(), file)?
            {
                bail!(
                    "error: cannot change unmerged '{file}'\n\
                     hint: resolve its merge conflicts and 'git vmr add' it \
                     first"
                );
            }
        }
        Ok(())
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
    /// Stages the manifest and the ignore files `changed` in the root repo,
    /// even if it ignores them.
    fn stage_membership(&self, root: &Path, changed: &[&str]) -> Result<()>
    {
        // Run git add
        let args = ["add", "--force", "--", MANIFEST];
        let output = self.output(root, args.iter().chain(changed))?;
        if !output.status.success()
        {
            bail!(
                "fatal: failed to stage .gitvmr and the ignore files: {}",
                stderr(&output)
            );
        }

        Ok(())
    }
}
