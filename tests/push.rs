mod common;

use common::{
    TestVmr, clone_repo, git, git_command, git_output, git_vmr, init_vmr,
    write_commit
};
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

fn init_bare_repo(path: &Path)
{
    fs::create_dir_all(path).expect("failed to create bare repo dir");
    git(path, ["init", "--bare"]);
}

fn setup_remote_and_clone(
    path: &Path,
    name: &str,
    file: &str
) -> (PathBuf, PathBuf)
{
    let remote = path.join("remotes").join(format!("{name}.git"));
    let work = path.join("vmr").join(name);
    init_bare_repo(&remote);
    clone_repo(&remote, &work);
    write_commit(&work, file, "initial\n", "initial");
    git(&work, ["push", "-u", "origin", "master"]);
    (remote, work)
}

fn head(path: &Path, rev: &str) -> String
{
    git_output(path, ["rev-parse", rev])
}

fn ref_exists(path: &Path, rev: &str) -> bool
{
    git_command()
        .args(["rev-parse", "--verify", rev])
        .current_dir(path)
        .output()
        .expect("failed to run git")
        .status
        .success()
}

#[test]
fn push_publishes_commits_across_multiple_child_repositories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "frontend.txt");
    write_commit(&backend, "backend.txt", "updated\n", "backend update");
    write_commit(&frontend, "frontend.txt", "updated\n", "frontend update");

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("backend")
                .and(predicate::str::contains("frontend"))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
    assert_eq!(head(&frontend_remote, "master"), head(&frontend, "master"));
}

#[test]
fn push_forwards_repository_and_refspec_arguments()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    git(&backend, ["checkout", "-b", "release"]);
    write_commit(&backend, "release.txt", "release\n", "release");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "release:refs/heads/release"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("(backend)")
                .and(predicate::str::contains("no remote (.)"))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&remote, "release"), head(&backend, "release"));
}

#[test]
fn push_treats_single_positional_argument_as_repository()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    git(&backend, ["remote", "rename", "origin", "main"]);
    write_commit(&backend, "README.md", "updated\n", "update");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "main"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("(backend)")
                .and(predicate::str::contains("no remote (.)"))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&remote, "master"), head(&backend, "master"));
    assert!(!ref_exists(&backend, "origin/master"));
}

#[test]
fn push_skips_non_git_children_and_empty_vmrs_succeed()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &[]);
    fs::create_dir(tmp.path().join("docs")).expect("failed to create docs dir");

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .arg("push")
        .assert()
        .success()
        .stdout("no remote\n")
        .stderr(predicate::str::is_empty());
}

#[test]
fn push_failure_does_not_stop_successful_repositories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (_backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "README.md");
    git(&backend, ["remote", "rename", "origin", "upstream"]);
    write_commit(&backend, "README.md", "backend\n", "backend update");
    write_commit(&frontend, "README.md", "frontend\n", "frontend update");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "master"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("(frontend)"))
        .stderr(predicate::str::contains(
            "fatal: 'origin' does not appear to be a git repository (backend)"
        ));

    assert_eq!(head(&frontend_remote, "master"), head(&frontend, "master"));
}

#[test]
fn push_reports_success_failure_and_failure_order_with_repository_suffixes()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["alpha", "backend", "zeta"]);
    let (_alpha_remote, alpha) =
        setup_remote_and_clone(tmp.path(), "alpha", "README.md");
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    let (_zeta_remote, zeta) =
        setup_remote_and_clone(tmp.path(), "zeta", "README.md");
    git(&alpha, ["remote", "rename", "origin", "upstream"]);
    git(&zeta, ["remote", "rename", "origin", "upstream"]);
    write_commit(&alpha, "README.md", "alpha\n", "alpha update");
    write_commit(&backend, "README.md", "backend\n", "backend update");
    write_commit(&zeta, "README.md", "zeta\n", "zeta update");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "master"])
        .assert()
        .failure()
        .stdout(
            predicate::str::contains(format!("To {}", backend_remote.display()))
                .and(predicate::str::contains("(backend)"))
        )
        .stderr(predicate::str::starts_with(
            "fatal: 'origin' does not appear to be a git repository (alpha, zeta)\n"
        ));
}

#[test]
fn push_delegates_missing_upstream_and_rejected_pushes_to_git_without_rollback()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    git(&backend, ["branch", "--unset-upstream"]);

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .failure()
        .stdout("no remote (.)\n")
        .stderr(
            predicate::str::contains("upstream")
                .and(predicate::str::contains("(backend)"))
        );

    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "README.md");
    let rejected_clone = tmp.path().join("rejected-clone");
    clone_repo(&backend_remote, &rejected_clone);
    write_commit(&rejected_clone, "README.md", "remote\n", "remote update");
    git(&rejected_clone, ["push", "origin", "master"]);
    git(&backend, ["branch", "--set-upstream-to=origin/master", "master"]);
    write_commit(&backend, "README.md", "local\n", "local update");
    write_commit(&frontend, "README.md", "frontend\n", "frontend update");

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .failure()
        .stdout(predicate::str::contains("(frontend)"))
        .stderr(predicate::str::contains("(backend)"));

    assert_eq!(head(&frontend_remote, "master"), head(&frontend, "master"));
    assert_ne!(head(&backend, "master"), head(&backend, "origin/master"));
}

#[test]
fn bare_push_pushes_novel_branches_and_skips_empty_branch_creations()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "docs", "frontend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "frontend.txt");
    let (docs_remote, docs) =
        setup_remote_and_clone(tmp.path(), "docs", "docs.txt");
    for work in [&backend, &frontend, &docs]
    {
        git(work, ["checkout", "-b", "feature"]);
        git(work, ["config", "push.autoSetupRemote", "true"]);
    }
    write_commit(&backend, "backend.txt", "feature\n", "backend feature");
    write_commit(&frontend, "frontend.txt", "feature\n", "frontend feature");

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("empty branch")
                .and(predicate::str::contains("(docs)"))
        )
        .stderr(predicate::str::is_empty());

    assert!(ref_exists(&backend_remote, "feature"));
    assert!(ref_exists(&frontend_remote, "feature"));
    assert!(!ref_exists(&docs_remote, "feature"));
    assert_eq!(head(&backend_remote, "feature"), head(&backend, "feature"));
    assert_eq!(head(&frontend_remote, "feature"), head(&frontend, "feature"));
}

#[test]
fn bare_push_does_not_recreate_a_branch_deleted_on_the_remote()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    git(&backend, ["checkout", "-b", "feature"]);
    write_commit(&backend, "feature.txt", "feature\n", "feature work");
    git(&backend, ["push", "-u", "origin", "feature"]);
    git(&backend, ["checkout", "master"]);
    git(&backend, ["merge", "--no-ff", "feature"]);
    git(&backend, ["push", "origin", "master"]);
    git(&backend, ["push", "origin", ":feature"]);
    git(&backend, ["checkout", "feature"]);

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .success()
        .stdout(predicate::str::contains("empty branch"))
        .stderr(predicate::str::is_empty());

    assert!(!ref_exists(&backend_remote, "feature"));
}

#[test]
fn bare_push_with_a_stale_local_picture_still_pushes()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    git(&backend, ["config", "push.autoSetupRemote", "true"]);
    git(&backend, ["checkout", "-b", "feature"]);
    write_commit(&backend, "feature.txt", "feature\n", "feature work");
    git(&backend, ["push", "origin", "feature:feature"]);
    // Forget the remote-tracking ref: the remote has the branch, but the
    // local picture no longer shows it.
    git(&backend, ["update-ref", "-d", "refs/remotes/origin/feature"]);

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not())
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&backend_remote, "feature"), head(&backend, "feature"));
}

#[test]
fn bare_push_with_every_repository_skipped_exits_zero_and_reports()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "frontend.txt");
    git(&backend, ["checkout", "-b", "feature"]);
    git(&frontend, ["checkout", "-b", "feature"]);

    git_vmr()
        .current_dir(&vmr)
        .arg("push")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "skipping 'feature': push would only create an empty branch on \
             'origin' (use 'git vmr foreach' to push anyway)"
        ))
        .stderr(predicate::str::is_empty());

    assert!(!ref_exists(&backend_remote, "feature"));
    assert!(!ref_exists(&frontend_remote, "feature"));
}

#[test]
fn mixed_refspec_list_pushes_only_the_useful_subset()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    // `master` gains novel commits; `feature` would be an empty branch
    // creation.
    git(&backend, ["branch", "feature"]);
    write_commit(&backend, "backend.txt", "updated\n", "backend update");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "master", "feature"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("skipping 'feature'")
                .and(predicate::str::contains("empty branch"))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
    assert!(!ref_exists(&backend_remote, "feature"));
}

#[test]
fn multiple_useful_refspecs_push_together_in_user_order()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    write_commit(&backend, "backend.txt", "updated\n", "backend update");
    git(&backend, ["branch", "release"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "master", "release"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not());

    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
    assert_eq!(head(&backend_remote, "release"), head(&backend, "release"));
}

#[test]
fn push_with_repository_argument_alone_classifies_against_that_remote()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    write_commit(&backend, "backend.txt", "updated\n", "backend update");

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not())
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
}

#[test]
fn repository_with_no_useful_refspecs_gets_no_invocation()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["docs"]);
    let (docs_remote, docs) =
        setup_remote_and_clone(tmp.path(), "docs", "docs.txt");
    git(&docs, ["branch", "feature"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "feature"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping 'feature'"))
        .stderr(predicate::str::is_empty());

    assert!(!ref_exists(&docs_remote, "feature"));
}

#[test]
fn identical_refspec_skip_reasons_group_across_repositories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (_backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    let (_frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "frontend.txt");
    git(&backend, ["branch", "feature"]);
    git(&frontend, ["branch", "feature"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "feature"])
        .assert()
        .success()
        .stdout(predicate::function(|stdout: &str| {
            stdout.matches("skipping 'feature'").count() == 1
        }))
        .stderr(predicate::str::is_empty());
}

#[test]
fn tag_refspec_is_always_pushed()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    // The tag points at a commit already on the remote.
    git(&backend, ["tag", "v1.0.0"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "v1.0.0"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not());

    assert!(ref_exists(&backend_remote, "v1.0.0"));
}

#[test]
fn delete_refspec_is_always_pushed()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    git(&backend, ["push", "origin", "master:gone-branch"]);
    assert!(ref_exists(&backend_remote, "gone-branch"));

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", ":gone-branch"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not());

    assert!(!ref_exists(&backend_remote, "gone-branch"));
}

#[test]
fn wildcard_refspec_is_skipped_as_unclassifiable()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    git(&backend, ["branch", "feature"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["push", "origin", "refs/heads/*:refs/heads/*"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("refs/heads/*:refs/heads/*")
                .and(predicate::str::contains("wildcard"))
        )
        .stderr(predicate::str::is_empty());

    assert!(!ref_exists(&backend_remote, "feature"));
}

#[test]
fn url_repository_argument_pushes_only_the_root_repo_there()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "backend.txt");
    write_commit(&backend, "backend.txt", "changed\n", "change");
    // The root repo has no remote, which a URL does not need.
    let target = tmp.path().join("remotes").join("target.git");
    init_bare_repo(&target);

    // Act
    git_vmr()
        .current_dir(&vmr)
        .args(["push", &target.display().to_string(), "master"])
        .assert()
        .success()
        .stdout(predicate::str::contains("skipping").not());

    // Assert
    assert_eq!(head(&target, "master"), head(&vmr, "master"));
    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
}

#[test]
fn push_uses_nested_working_dir_and_global_c_option_for_discovery()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir_all(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let (backend_remote, backend) =
        setup_remote_and_clone(tmp.path(), "backend", "README.md");
    let (frontend_remote, frontend) =
        setup_remote_and_clone(tmp.path(), "frontend", "README.md");
    write_commit(&backend, "README.md", "backend once\n", "backend once");
    write_commit(&frontend, "README.md", "frontend once\n", "frontend once");

    git_vmr()
        .current_dir(&frontend)
        .arg("push")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("backend")
                .and(predicate::str::contains("frontend"))
        )
        .stderr(predicate::str::is_empty());

    write_commit(&backend, "README.md", "backend twice\n", "backend twice");
    write_commit(&frontend, "README.md", "frontend twice\n", "frontend twice");

    git_vmr()
        .arg("-C")
        .arg(&frontend)
        .arg("push")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("backend")
                .and(predicate::str::contains("frontend"))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(head(&backend_remote, "master"), head(&backend, "master"));
    assert_eq!(head(&frontend_remote, "master"), head(&frontend, "master"));
}

#[test]
fn push_warns_about_a_child_repo_with_a_remote_but_no_manifest_url()
{
    // Arrange: neither child repo has a manifest URL; only `backend` has a
    // remote
    let vmr = TestVmr::with_repos(&["backend", "scratch"]);
    let remote = vmr.sibling("backend.git");
    init_bare_repo(&remote);
    git(&vmr.repo("backend"), [
        "remote",
        "add",
        "origin",
        remote.to_str().expect("remote path should be UTF-8")
    ]);
    git(&vmr.repo("backend"), ["tag", "v1"]);
    fs::write(
        vmr.path().join(".gitvmr"),
        "[repo.backend]\npath = \"backend\"\n\n\
         [repo.scratch]\npath = \"scratch\"\n"
    )
    .expect("failed to write manifest");
    let warning = "warning: 'backend' has no URL in .gitvmr, so clones of \
                   this VMR won't include it\n";

    // Act + Assert: a push that succeeds
    git_vmr()
        .current_dir(vmr.path())
        .args(["push", "origin", "refs/tags/v1"])
        .assert()
        .success()
        .stderr(warning);

    // Act + Assert: a push that fails
    fs::remove_dir_all(&remote).expect("failed to remove remote");
    git_vmr()
        .current_dir(vmr.path())
        .args(["push", "origin", "refs/tags/v1"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(warning));
}
