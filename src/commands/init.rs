use crate::cli::CliContext;
use crate::git::{Git, stderr};
use crate::render::Rendered;
use crate::vmr::{
    self, Candidate, Declarable, IgnoreFiles, Layout, MANIFEST, Manifest,
    ManifestEditor, Membership, RepoPath, skipped
};
use anyhow::{Context, Result, bail};
use path_clean::PathClean;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

/// Create an empty virtual monorepo or reinitialize an existing one
#[derive(clap::Args)]
pub struct InitArgs
{
    /// If you provide a directory, the command is run inside it. If this
    /// directory does not exist, it will be created
    #[arg(value_name = "directory")]
    pub directory: Option<PathBuf>
}

pub fn run(context: &CliContext, args: &InitArgs) -> Result<Rendered>
{
    let working_dir = &context.working_dir;

    // Resolve init target directory
    let target_dir = match args.directory.as_deref()
    {
        // Resolve provided directory against the effective working directory
        Some(directory) => working_dir.join(directory).clean(),

        // If none provided, use the effective working directory
        None => working_dir.to_path_buf()
    };

    // Ensure the target path is a directory
    if target_dir.exists() && !target_dir.is_dir()
    {
        bail!(
            "fatal: cannot initialize '{}': Not a directory",
            target_dir.display()
        );
    }

    // Create target directory
    fs::create_dir_all(&target_dir).with_context(|| {
        format!(
            "fatal: failed to create init directory '{}'",
            target_dir.display()
        )
    })?;

    let git = &context.git;
    let manifest_path = target_dir.join(MANIFEST);
    let mut rendered = Rendered::default();

    // Reinitialize, refuse or convert by what the target already holds
    match Layout::of(&target_dir)
    {
        // An existing manifest is left alone: declaring later is `add`'s job
        Layout::Root | Layout::ManifestWithoutGit =>
        {
            git.init_root(&target_dir)?;
            rendered.stdout = format!(
                "Reinitialized existing virtual monorepo in {}\n",
                target_dir.display()
            );
            return Ok(rendered);
        }

        Layout::LegacyWorktreeRoot =>
            return Err(vmr::legacy_worktree_root_error(&target_dir)),

        // Convert a legacy VMR, whose marker directory held only config
        Layout::LegacyVmr =>
        {
            fs::remove_dir_all(&manifest_path).with_context(|| {
                format!("fatal: failed to remove '{}'", manifest_path.display())
            })?;
            rendered.stdout.push_str("Removed legacy .gitvmr directory\n");
        }

        Layout::NoManifest =>
        {}
    }

    // Make the target a root repo
    git.init_root(&target_dir)?;
    let _ = writeln!(
        rendered.stdout,
        "Initialized virtual monorepo in {}",
        target_dir.display()
    );

    // Backfill the manifest from the Git repositories already present, all
    // of them undeclared against an empty manifest
    let membership = Membership::read(&target_dir, &Manifest::default())?;
    let mut editor = ManifestEditor::new();
    let mut declared = Vec::new();
    let mut ignored = Vec::new();
    let unignored = IgnoreFiles::read(&target_dir)?
        .unignored(git, membership.undeclared().iter().map(String::as_str))?;
    for name in membership.undeclared()
    {
        let candidate = Candidate::assess(git, &membership, name)?;
        let reason = match candidate.declarable()
        {
            Ok(Declarable { declaration, warning }) =>
            {
                editor.declare(&declaration);
                let _ =
                    writeln!(rendered.stdout, "{}", declaration.announcement());
                rendered.stderr.extend(warning);
                declared.push(declaration.path);
                if !unignored.contains(&name.as_str())
                {
                    ignored.push(name.as_str());
                }
                continue;
            }
            Err(reason) => reason
        };
        rendered.stderr.push_str(&skipped(name, &reason));
    }

    // Mention the declared repos that were ignored: without a manifest, that
    // can mean a repo of its own as well as one that should stay local
    if !ignored.is_empty()
    {
        let _ = writeln!(
            rendered.stderr,
            "hint: '{}' were already ignored; to keep one out of the VMR, use \
             'git vmr rm --cached <path>'",
            ignored.join("', '")
        );
    }

    // Write manifest
    fs::write(&manifest_path, editor.to_string()).with_context(|| {
        format!("fatal: failed to write '{}'", manifest_path.display())
    })?;

    // Ignore the declared child repos in the root repo
    let mut files = MANIFEST.to_owned();
    if !declared.is_empty()
    {
        let paths = declared.iter().map(RepoPath::as_str).collect::<Vec<_>>();
        IgnoreFiles::read(&target_dir)?.ignore(&paths)?;
        for name in IgnoreFiles::NAMES
        {
            let _ = write!(files, " {name}");
        }
    }

    // Suggest next steps: until its first commit the root repo is unborn
    let _ = write!(
        rendered.stdout,
        "\nNext, commit the manifest and add a remote:\n  \
         git add {files}\n  \
         git commit -m \"Create virtual monorepo\"\n  \
         git remote add origin <url>\n"
    );

    Ok(rendered)
}

impl Git
{
    /// Makes `dir` a Git repository unless it already is one.
    fn init_root(&self, dir: &Path) -> Result<()>
    {
        // Keep an existing Git repository
        if dir.join(".git").exists()
        {
            return Ok(());
        }

        // Run git init
        let output = self.output(dir, ["init", "--quiet"])?;
        if !output.status.success()
        {
            bail!("fatal: git init failed: {}", stderr(&output));
        }

        Ok(())
    }
}
