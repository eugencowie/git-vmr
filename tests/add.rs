mod common;

use common::{
    commit_file, declare, git, git_command, git_output, git_vmr, init_repo,
    init_vmr
};
use predicates::prelude::*;
use std::fs;
use std::path::Path;

fn staged_names(repo: &Path) -> String
{
    git_output(repo, ["diff", "--cached", "--name-only"])
}

fn staged_status(repo: &Path) -> String
{
    git_output(repo, ["diff", "--cached", "--name-status"])
}

#[test]
fn add_stages_file_from_vmr_root()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");
    fs::write(backend.join("src.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "backend/src.rs"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::is_empty());

    assert_eq!(staged_names(&backend), "src.rs");
}

#[test]
fn add_stages_paths_across_multiple_repositories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");
    fs::write(backend.join("src.rs"), "changed\n")
        .expect("failed to write file");
    fs::write(frontend.join("app.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "backend/src.rs", "frontend/app.rs"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::is_empty());

    assert_eq!(staged_names(&backend), "src.rs");
    assert_eq!(staged_names(&frontend), "app.rs");
}

#[test]
fn add_stages_from_child_repo_and_with_working_dir_argument()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");
    fs::write(backend.join("src.rs"), "changed\n")
        .expect("failed to write file");
    fs::write(backend.join("lib.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(&frontend)
        .args(["add", "../backend/src.rs"])
        .assert()
        .success();
    git_vmr()
        .current_dir(tmp.path())
        .arg("-C")
        .arg(&frontend)
        .args(["add", "../backend/lib.rs"])
        .assert()
        .success();

    assert_eq!(staged_names(&backend), "lib.rs\nsrc.rs");
}

#[test]
fn add_dot_stages_all_repos_from_root_and_current_subtree_from_child()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    fs::create_dir(tmp.path().join("docs")).expect("failed to create docs dir");
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");
    fs::create_dir(frontend.join("src")).expect("failed to create src dir");
    fs::write(backend.join("root.rs"), "changed\n")
        .expect("failed to write file");
    fs::write(frontend.join("src/app.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "."])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::is_empty());

    assert_eq!(staged_names(&backend), "root.rs");
    assert_eq!(staged_names(&frontend), "src/app.rs");

    git(&backend, ["reset"]);
    git(&frontend, ["reset"]);
    fs::write(frontend.join("src/other.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(frontend.join("src"))
        .args(["add", "."])
        .assert()
        .success();

    assert_eq!(staged_names(&backend), "");
    assert_eq!(staged_names(&frontend), "src/app.rs\nsrc/other.rs");
}

#[test]
fn add_stages_untracked_and_deleted_files()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "old.rs");
    fs::write(backend.join("new.rs"), "changed\n")
        .expect("failed to write file");
    fs::remove_file(backend.join("old.rs")).expect("failed to delete file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "backend/new.rs", "backend/old.rs"])
        .assert()
        .success();

    let diff = git_output(&backend, ["diff", "--cached", "--name-status"]);
    assert!(diff.contains("A\tnew.rs"), "unexpected diff: {diff}");
    assert!(diff.contains("D\told.rs"), "unexpected diff: {diff}");
}

#[test]
fn add_stages_a_root_file_in_the_root_repo()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");
    fs::create_dir(tmp.path().join("docs")).expect("failed to create docs dir");
    fs::write(tmp.path().join("docs/guide.md"), "guide\n")
        .expect("failed to write root file");

    // Act
    git_vmr()
        .current_dir(tmp.path().join("backend"))
        .args(["add", "../docs/guide.md"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::is_empty());

    // Assert
    assert_eq!(staged_names(tmp.path()), "docs/guide.md");
    assert_eq!(staged_names(&backend), "");
}

#[test]
fn add_rejects_invalid_paths_before_staging_any_repo()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    fs::create_dir(tmp.path().join("vendor")).expect("failed to create dir");
    init_repo(&tmp.path().join("vendor/lib"));
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");
    fs::write(backend.join("src.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "backend/src.rs", "vendor/lib/lib.rs"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "error: 'vendor/lib/lib.rs' is inside nested Git repository \
             'vendor/lib', which is not a member repo"
        ));
    assert_eq!(staged_names(&backend), "");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "../outside.txt"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty());

    assert_eq!(staged_names(&backend), "");
    assert_eq!(staged_names(tmp.path()), "");
}

fn assert_add_all_stages_every_repo(flag: &str)
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "old.rs");
    commit_file(&frontend, "app.rs");
    fs::write(backend.join("new.rs"), "new\n").expect("failed to write file");
    fs::write(backend.join("old.rs"), "changed\n")
        .expect("failed to write file");
    fs::remove_file(frontend.join("app.rs")).expect("failed to delete file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", flag])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::is_empty());

    let backend_diff = staged_status(&backend);
    assert!(
        backend_diff.contains("A\tnew.rs"),
        "unexpected diff: {backend_diff}"
    );
    assert!(
        backend_diff.contains("M\told.rs"),
        "unexpected diff: {backend_diff}"
    );
    assert_eq!(staged_status(&frontend), "D\tapp.rs");
}

#[test]
fn add_all_short_stages_every_repo_without_pathspecs()
{
    assert_add_all_stages_every_repo("-A");
}

#[test]
fn add_all_long_stages_every_repo_without_pathspecs()
{
    assert_add_all_stages_every_repo("--all");
}

#[test]
fn add_all_without_pathspecs_stages_every_repo_from_child()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "old.rs");
    commit_file(&frontend, "app.rs");
    fs::write(backend.join("old.rs"), "changed\n")
        .expect("failed to write file");
    fs::write(frontend.join("new.rs"), "new\n").expect("failed to write file");

    git_vmr().current_dir(&frontend).args(["add", "-A"]).assert().success();

    assert_eq!(staged_status(&backend), "M\told.rs");
    assert_eq!(staged_status(&frontend), "A\tnew.rs");
}

#[test]
fn add_all_with_pathspecs_preserves_routed_scoping()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "old.rs");
    commit_file(&frontend, "app.rs");
    fs::write(backend.join("old.rs"), "changed\n")
        .expect("failed to write file");
    fs::write(backend.join("other.rs"), "other\n")
        .expect("failed to write file");
    fs::write(frontend.join("app.rs"), "changed\n")
        .expect("failed to write file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "-A", "backend/old.rs", "frontend/app.rs"])
        .assert()
        .success();

    assert_eq!(staged_names(&backend), "old.rs");
    assert_eq!(staged_names(&frontend), "app.rs");
}

fn assert_force_stages_ignored_file(flag: &str)
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");
    fs::write(backend.join(".gitignore"), "*.log\n")
        .expect("failed to write gitignore");
    fs::write(backend.join("generated.log"), "ignored\n")
        .expect("failed to write ignored file");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", flag, "backend/generated.log"])
        .assert()
        .success();

    assert_eq!(staged_names(&backend), "generated.log");
}

#[test]
fn add_force_short_stages_ignored_file()
{
    assert_force_stages_ignored_file("-f");
}

#[test]
fn add_force_long_stages_ignored_file()
{
    assert_force_stages_ignored_file("--force");
}

#[test]
fn add_chmod_updates_executable_bit_in_index()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "script.sh");

    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "--chmod=+x", "backend/script.sh"])
        .assert()
        .success();
    assert_eq!(
        git_output(&backend, ["diff", "--cached", "--summary"]),
        "mode change 100644 => 100755 script.sh"
    );

    git(&backend, ["commit", "-m", "chmod"]);
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "--chmod=-x", "backend/script.sh"])
        .assert()
        .success();
    assert_eq!(
        git_output(&backend, ["diff", "--cached", "--summary"]),
        "mode change 100755 => 100644 script.sh"
    );
}

#[test]
fn add_flags_reject_invalid_paths_before_staging_any_repo()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    init_repo(&backend);
    commit_file(&backend, "src.rs");

    for args in [
        vec!["add", "--force", "backend/src.rs", "../outside.txt"],
        vec!["add", "-A", "backend/src.rs", "../outside.txt"],
        vec!["add", "--chmod=+x", "../outside.sh"]
    ]
    {
        fs::write(backend.join("src.rs"), "changed\n")
            .expect("failed to write file");
        git_vmr()
            .current_dir(tmp.path())
            .args(args)
            .assert()
            .failure()
            .stdout(predicate::str::is_empty());
        assert_eq!(staged_names(&backend), "");
    }
}

/// A VMR with one commit in its root repo and no child repos declared.
fn empty_vmr() -> tempfile::TempDir
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &[]);
    tmp
}

/// An undeclared repo at `vmr/name` holding an untracked `notes.md`, with
/// `origin` as its remote if given.
fn undeclared_repo(vmr: &Path, name: &str, origin: Option<&str>)
{
    let repo = vmr.join(name);
    init_repo(&repo);
    if let Some(origin) = origin
    {
        git(&repo, ["remote", "add", "origin", origin]);
    }
    fs::write(repo.join("notes.md"), "notes\n").expect("failed to write file");
}

fn read(path: &Path) -> String
{
    fs::read_to_string(path).expect("failed to read file")
}

#[test]
fn add_declares_an_undeclared_repo_and_stages_its_changes()
{
    // Arrange: a hand-edited manifest, with `backend` already declared
    let tmp = empty_vmr();
    let kept = "# Services\n[repo.backend]\npath = \"backend\" # main\n";
    fs::write(tmp.path().join(".gitvmr"), kept).expect("failed to write");
    fs::write(tmp.path().join(".gitignore"), "/backend/\n*.log")
        .expect("failed to write .gitignore");
    init_repo(&tmp.path().join("backend"));
    undeclared_repo(tmp.path(), "scratch", Some("https://host/scratch.git"));

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch"])
        .assert()
        .success()
        .stdout("Declared 'scratch'\n")
        .stderr(predicate::str::is_empty());

    // Assert
    assert_eq!(
        read(&tmp.path().join(".gitvmr")),
        format!(
            "{kept}\n[repo.scratch]\npath = \"scratch\"\nurl = \
             \"https://host/scratch.git\"\n"
        )
    );
    assert_eq!(
        read(&tmp.path().join(".gitignore")),
        "/backend/\n*.log\n/scratch/\n"
    );
    assert_eq!(read(&tmp.path().join(".ignore")), "!/scratch/\n");
    assert_eq!(staged_names(tmp.path()), ".gitignore\n.gitvmr\n.ignore");
    assert_eq!(staged_names(&tmp.path().join("scratch")), "notes.md");
}

#[test]
fn add_of_a_path_inside_an_undeclared_repo_stages_only_that_path()
{
    // Arrange: no origin, so no URL to declare
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "scratch", None);
    fs::write(tmp.path().join("scratch/other.md"), "other\n")
        .expect("failed to write file");

    // Act
    git_vmr()
        .current_dir(tmp.path().join("scratch"))
        .args(["add", "notes.md"])
        .assert()
        .success()
        .stdout("Declared 'scratch' without a URL\n")
        .stderr(predicate::str::is_empty());

    // Assert
    assert_eq!(
        read(&tmp.path().join(".gitvmr")),
        "[repo.scratch]\npath = \"scratch\"\n"
    );
    assert_eq!(staged_names(&tmp.path().join("scratch")), "notes.md");
}

#[test]
fn add_all_leaves_undeclared_repos_undeclared()
{
    for args in [["add", "-A"].as_slice(), &["add", "."], &["add", "-Af"]]
    {
        // Arrange: `backend` is declared, `local` ignored
        let tmp = tempfile::tempdir().expect("failed to create temp dir");
        init_vmr(tmp.path(), &["backend"]);
        fs::write(tmp.path().join(".gitignore"), "/backend/\nlocal/\n")
            .expect("failed to write .gitignore");
        init_repo(&tmp.path().join("backend"));
        commit_file(&tmp.path().join("backend"), "README.md");
        undeclared_repo(tmp.path(), "local", None);
        commit_file(&tmp.path().join("local"), "README.md");
        undeclared_repo(tmp.path(), "api", None);
        undeclared_repo(tmp.path(), "web", Some("https://host/web.git"));
        fs::write(tmp.path().join("README.md"), "root\n")
            .expect("failed to write file");

        // Act
        git_vmr()
            .current_dir(tmp.path())
            .args(args)
            .assert()
            .success()
            .stdout(predicate::str::is_empty())
            .stderr(
                "warning: skipped 'api', 'web': not declared\n\
                 hint: use 'git vmr add <path>' to declare a repo, or add it \
                 to .gitignore\n"
            );

        // Assert: no repo is embedded in the root repo
        assert_eq!(
            staged_names(tmp.path()),
            ".gitignore\nREADME.md",
            "{args:?}"
        );
        for name in ["api", "web", "local"]
        {
            assert_eq!(staged_names(&tmp.path().join(name)), "");
        }
    }
}

#[test]
fn add_all_never_embeds_a_child_repo_the_root_repo_does_not_ignore()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    fs::write(tmp.path().join(".gitignore"), "")
        .expect("failed to write .gitignore");
    init_repo(&tmp.path().join("backend"));
    commit_file(&tmp.path().join("backend"), "README.md");

    // Act
    git_vmr().current_dir(tmp.path()).args(["add", "-A"]).assert().success();

    // Assert
    assert_eq!(staged_names(tmp.path()), ".gitignore");
}

#[test]
fn add_declares_an_ignored_repo_only_when_forced()
{
    // Arrange
    let tmp = empty_vmr();
    fs::write(tmp.path().join(".gitignore"), "local/\n")
        .expect("failed to write .gitignore");
    undeclared_repo(tmp.path(), "local", None);

    // Act + Assert: refused, writing nothing
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "local"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            "error: 'local' is ignored and not declared\n\
             hint: use -f to declare it\n"
        );
    assert_eq!(read(&tmp.path().join(".gitvmr")), "");

    // Act + Assert: forced
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "-f", "local"])
        .assert()
        .success()
        .stdout("Declared 'local' without a URL\n");
    assert_eq!(staged_names(&tmp.path().join("local")), "notes.md");
}

#[test]
fn add_leaves_a_repo_whose_directory_the_root_repo_tracks_undeclared()
{
    // Arrange: `vendor` became a repo after the root repo tracked it
    let tmp = empty_vmr();
    commit_file(tmp.path(), "vendor/lib.rs");
    git(&tmp.path().join("vendor"), ["init", "--quiet"]);
    fs::write(tmp.path().join("vendor/lib.rs"), "changed\n")
        .expect("failed to write file");

    // Act + Assert: naming it fails
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "vendor"])
        .assert()
        .failure()
        .stderr(
            "error: cannot declare 'vendor': the root repo tracks files under \
             it\n"
        );

    // Act + Assert: covering it warns, and stages it in the root repo as git
    // does
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "-A"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(
            "warning: skipped 'vendor': the root repo tracks files under it\n"
        );
    assert_eq!(staged_names(tmp.path()), "vendor/lib.rs");
}

#[test]
fn add_refuses_a_repo_whose_name_another_declaration_uses()
{
    // Arrange: the name `web` declares the child repo at `frontend`
    let tmp = empty_vmr();
    let manifest = "[repo.web]\npath = \"frontend\"\n";
    fs::write(tmp.path().join(".gitvmr"), manifest).expect("failed to write");
    undeclared_repo(tmp.path(), "web", None);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "web"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "error: cannot declare 'web': .gitvmr already uses that name for \
             'frontend'\n"
        ));

    // Assert
    assert_eq!(read(&tmp.path().join(".gitvmr")), manifest);
}

#[test]
fn add_declares_nothing_when_another_path_is_invalid()
{
    // Arrange
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "scratch", None);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch", "../outside.txt"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty());

    // Assert
    assert_eq!(read(&tmp.path().join(".gitvmr")), "");
    assert_eq!(staged_names(tmp.path()), "");
}

#[test]
fn add_never_changes_the_url_of_a_declared_repo()
{
    // Arrange: `backend` now points at a fork
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    undeclared_repo(tmp.path(), "backend", Some("git@host:fork/backend.git"));
    let manifest = read(&tmp.path().join(".gitvmr"));

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "backend"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());

    // Assert
    assert_eq!(read(&tmp.path().join(".gitvmr")), manifest);
}

#[test]
fn add_still_reports_declarations_when_staging_fails()
{
    // Arrange
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "scratch", None);

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch/missing.md"])
        .assert()
        .failure()
        .stdout("Declared 'scratch' without a URL\n")
        .stderr(predicate::str::contains("missing.md"));
}

#[test]
fn add_refuses_to_declare_during_a_manifest_conflict()
{
    // Arrange: two branches declare different repos at the same place
    let tmp = empty_vmr();
    for (branch, name) in [("one", "api"), ("two", "web")]
    {
        git(tmp.path(), ["switch", "--quiet", "--create", branch, "master"]);
        declare(tmp.path(), &[name]);
        git(tmp.path(), ["commit", "--quiet", "--all", "-m", name]);
    }
    undeclared_repo(tmp.path(), "scratch", None);
    git_command()
        .current_dir(tmp.path())
        .args(["merge", "one"])
        .output()
        .expect("failed to run git");
    let conflicted = read(&tmp.path().join(".gitvmr"));
    assert!(conflicted.contains("<<<<<<<"));

    // Act + Assert: declaring would resolve the conflict
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "error: cannot change unmerged '.gitvmr'"
        ));
    assert_eq!(read(&tmp.path().join(".gitvmr")), conflicted);

    // Act + Assert: other commands use the manifest in `HEAD`
    git_vmr().current_dir(tmp.path()).arg("status").assert().success().stderr(
        predicate::str::contains(
            "warning: '.gitvmr' has merge conflicts; using the version \
                 from HEAD"
        )
        .and(predicate::str::contains("'web' declared"))
    );
}

#[test]
fn branches_that_declare_repos_in_different_places_merge_cleanly()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["docs", "server"]);
    for (branch, name) in [("one", "api"), ("two", "web")]
    {
        git(tmp.path(), ["switch", "--quiet", "--create", branch, "master"]);
        undeclared_repo(tmp.path(), name, None);
        git_vmr()
            .current_dir(tmp.path())
            .args(["add", name])
            .assert()
            .success();
        git(tmp.path(), ["commit", "--quiet", "-m", name]);
    }

    // Act
    git(tmp.path(), ["merge", "--quiet", "one"]);

    // Assert
    assert_eq!(
        read(&tmp.path().join(".gitignore")),
        "/api/\n/docs/\n/server/\n/web/\n"
    );
}

#[test]
fn add_keeps_ignore_files_that_are_not_utf_8()
{
    // Arrange
    let tmp = empty_vmr();
    let gitignore = tmp.path().join(".gitignore");
    fs::write(&gitignore, b"# caf\xe9\r\n*.log\r\n")
        .expect("failed to write .gitignore");
    undeclared_repo(tmp.path(), "scratch", None);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch"])
        .assert()
        .success();

    // Assert: the new line ends like the others
    assert_eq!(
        fs::read(&gitignore).expect("failed to read .gitignore"),
        b"# caf\xe9\r\n*.log\r\n/scratch/\r\n"
    );
}

#[test]
fn add_of_a_pattern_leaves_the_undeclared_repos_it_matches_undeclared()
{
    // Arrange
    let tmp = empty_vmr();
    for name in ["new", "web"]
    {
        undeclared_repo(tmp.path(), name, None);
        commit_file(&tmp.path().join(name), "README.md");
    }
    for file in ["README.md", "notes.txt"]
    {
        fs::write(tmp.path().join(file), "root\n")
            .expect("failed to write file");
    }

    // Act + Assert: a pattern that matches one repo
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "n*"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("skipped 'new': not declared"));
    assert_eq!(staged_names(tmp.path()), "notes.txt");

    // Act + Assert: a pattern that matches none
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "*.md"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());
    assert_eq!(staged_names(tmp.path()), "README.md\nnotes.txt");
}

#[test]
fn add_of_a_pattern_by_force_never_embeds_a_child_repo()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    init_repo(&tmp.path().join("backend"));
    commit_file(&tmp.path().join("backend"), "README.md");
    fs::write(tmp.path().join("notes.txt"), "root\n")
        .expect("failed to write file");

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "--force", "*"])
        .assert()
        .success();

    // Assert
    assert_eq!(staged_names(tmp.path()), "notes.txt");
}

#[test]
fn add_all_passes_over_an_ignored_repo_whatever_its_name()
{
    // Arrange: git quotes a name like this one in its output
    let tmp = empty_vmr();
    fs::write(tmp.path().join(".gitignore"), "caf*\n")
        .expect("failed to write .gitignore");
    undeclared_repo(tmp.path(), "caf\u{e9}", None);

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "-A"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());
}

#[test]
fn add_ignores_a_repo_named_like_a_pattern()
{
    // Arrange
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "lib[1]", None);
    commit_file(&tmp.path().join("lib[1]"), "README.md");

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "lib[1]"])
        .assert()
        .success();

    // Assert
    assert_eq!(read(&tmp.path().join(".gitignore")), "/lib\\[1\\]/\n");
    assert_eq!(
        git_output(tmp.path(), ["status", "--porcelain", "--", "lib*"]),
        ""
    );
}

#[test]
fn add_omits_an_origin_that_means_another_place_in_the_manifest()
{
    // Arrange
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "scratch", Some("../../scratch.git"));

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch"])
        .assert()
        .success()
        .stdout("Declared 'scratch' without a URL\n")
        .stderr(
            "warning: 'scratch' has a relative origin, '../../scratch.git', \
             which .gitvmr would resolve against the root repo's; add its URL \
             to .gitvmr by hand\n"
        );

    // Assert
    assert_eq!(
        read(&tmp.path().join(".gitvmr")),
        "[repo.scratch]\npath = \"scratch\"\n"
    );
}

#[test]
fn add_declares_the_origin_url_git_fetches_from()
{
    // Arrange: pushes go to both URLs, fetches come from the first
    let tmp = empty_vmr();
    undeclared_repo(tmp.path(), "scratch", Some("https://host/a.git"));
    git(&tmp.path().join("scratch"), [
        "remote",
        "set-url",
        "--add",
        "origin",
        "https://host/b.git"
    ]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["add", "scratch"])
        .assert()
        .success();

    // Assert
    assert!(read(&tmp.path().join(".gitvmr")).contains("https://host/a.git"));
}
