mod common;

use common::{
    declare, git, git_command, git_output, git_vmr, init_repo, init_vmr,
    write_commit
};
use predicates::prelude::*;
use std::fs;
use std::path::Path;

fn run_git(command: &mut std::process::Command)
{
    let output = command.output().expect("failed to run git");
    assert!(
        output.status.success(),
        "git failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

fn setup_repo_with_initial_commit(path: &Path)
{
    init_repo(path);
    write_commit(path, "README.md", "initial\n", "initial");
}

fn create_branch(path: &Path, branch: &str)
{
    git(path, ["branch", branch]);
}

fn setup_repo_behind_upstream(
    path: &Path,
    remote: &Path,
    seed: &Path,
    behind_count: usize
)
{
    fs::create_dir_all(remote.parent().unwrap())
        .expect("failed to create remote parent");
    run_git(git_command().arg("init").arg("--bare").arg(remote));
    run_git(git_command().arg("clone").arg(remote).arg(seed));
    git(seed, ["config", "user.email", "test@example.com"]);
    git(seed, ["config", "user.name", "Test User"]);
    write_commit(seed, "README.md", "initial\n", "initial");
    git(seed, ["branch", "-M", "develop"]);
    git(seed, ["push", "-u", "origin", "develop"]);
    git(remote, ["symbolic-ref", "HEAD", "refs/heads/develop"]);
    run_git(git_command().arg("clone").arg(remote).arg(path));
    git(path, ["switch", "-c", "other"]);

    for index in 1..=behind_count
    {
        write_commit(
            seed,
            "remote.txt",
            &format!("remote {index}\n"),
            &format!("remote {index}")
        );
    }

    git(seed, ["push"]);
    git(path, ["fetch", "origin"]);
}

fn count_occurrences(haystack: &str, needle: &str) -> usize
{
    haystack.match_indices(needle).count()
}

fn current_branch(path: &Path) -> String
{
    git_output(path, ["branch", "--show-current"])
}

#[test]
fn switch_shared_branch_across_multiple_child_repositories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    create_branch(tmp.path(), "feature/auth");
    create_branch(&backend, "feature/auth");
    create_branch(&frontend, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to branch 'feature/auth'")
                .and(predicate::str::contains("(backend, frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(tmp.path()), "feature/auth");
    assert_eq!(current_branch(&backend), "feature/auth");
    assert_eq!(current_branch(&frontend), "feature/auth");
}

#[test]
fn switch_normalizes_behind_counts_before_grouping_success_output()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_behind_upstream(
        &backend,
        &tmp.path().join("remotes/backend.git"),
        &tmp.path().join("seeds/backend"),
        20
    );
    setup_repo_behind_upstream(
        &frontend,
        &tmp.path().join("remotes/frontend.git"),
        &tmp.path().join("seeds/frontend"),
        6
    );
    create_branch(tmp.path(), "develop");

    let assert = git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "develop"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();

    assert_eq!(
        count_occurrences(
            &stdout,
            "Your branch is behind 'origin/develop', and can be fast-forwarded."
        ),
        1
    );
    assert!(stdout.contains(
        "Your branch is behind 'origin/develop', and can be fast-forwarded. \
         (backend, frontend)"
    ));
    assert!(!stdout.contains("by 20 commits"));
    assert!(!stdout.contains("by 6 commits"));
    assert_eq!(current_branch(&backend), "develop");
    assert_eq!(current_branch(&frontend), "develop");
}

#[test]
fn switch_skips_non_git_children_and_empty_vmr_switches_root()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &[]);
    fs::create_dir(tmp.path().join("docs")).expect("failed to create docs dir");
    create_branch(tmp.path(), "feature/auth");

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .success()
        .stdout(predicate::str::diff("Switched to branch 'feature/auth'\n"))
        .stderr(predicate::str::is_empty());

    // Arrange
    git(tmp.path(), ["switch", "master"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);
    create_branch(&backend, "feature/auth");
    declare(tmp.path(), &["backend"]);
    git(tmp.path(), ["commit", "--quiet", "--all", "-m", "Declare backend"]);
    git(tmp.path(), ["branch", "--force", "feature/auth"]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to branch 'feature/auth'")
                .and(predicate::str::contains("(backend)").not())
                .and(predicate::str::contains("docs").not())
        )
        .stderr(predicate::str::is_empty());

    // Assert
    assert_eq!(current_branch(&backend), "feature/auth");
}

#[test]
fn switch_missing_branch_fails_only_that_repository_and_still_attempts_others()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend", "tools"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    let tools = tmp.path().join("tools");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    setup_repo_with_initial_commit(&tools);
    create_branch(tmp.path(), "feature/auth");
    create_branch(&backend, "feature/auth");
    create_branch(&tools, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .failure()
        .stdout(
            predicate::str::contains("Switched to branch 'feature/auth'")
                .and(predicate::str::contains("backend"))
                .and(predicate::str::contains("tools"))
        )
        .stderr(predicate::str::contains(
            "fatal: invalid reference: feature/auth (frontend)"
        ));

    assert_eq!(current_branch(&backend), "feature/auth");
    assert_eq!(current_branch(&frontend), "master");
    assert_eq!(current_branch(&tools), "feature/auth");
}

#[test]
fn switch_successes_are_not_rolled_back_after_later_failure()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    create_branch(&backend, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "Switched to branch 'feature/auth' (backend)"
        ))
        .stderr(predicate::str::contains(
            "fatal: invalid reference: feature/auth (., frontend)"
        ));

    assert_eq!(current_branch(&backend), "feature/auth");
    assert_eq!(current_branch(&frontend), "master");
}

#[test]
fn switch_reports_multiple_failures_in_repository_name_order()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["alpha", "has-branch", "zeta"]);
    let alpha = tmp.path().join("alpha");
    let has_branch = tmp.path().join("has-branch");
    let zeta = tmp.path().join("zeta");
    setup_repo_with_initial_commit(&alpha);
    setup_repo_with_initial_commit(&has_branch);
    setup_repo_with_initial_commit(&zeta);
    create_branch(&has_branch, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .failure()
        .stderr(predicate::str::starts_with(
            "fatal: invalid reference: feature/auth (., alpha, zeta)\n"
        ));
}

#[test]
fn switch_dirty_worktree_protection_is_delegated_to_git()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);
    git(&backend, ["checkout", "-b", "feature/auth"]);
    write_commit(&backend, "README.md", "feature\n", "feature");
    git(&backend, ["checkout", "master"]);
    fs::write(backend.join("README.md"), "local\n")
        .expect("failed to write local change");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature/auth"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "error: Your local changes to the following files would be overwritten by checkout:"
        ));

    assert_eq!(current_branch(&backend), "master");
}

#[test]
fn switch_uses_nested_working_dir_and_global_c_option_for_discovery()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    create_branch(tmp.path(), "feature/auth");
    create_branch(&backend, "feature/auth");
    create_branch(&frontend, "feature/auth");

    git_vmr()
        .current_dir(&frontend)
        .args(["switch", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to branch 'feature/auth'")
                .and(predicate::str::contains("(backend, frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    git(tmp.path(), ["switch", "master"]);
    git(&backend, ["switch", "master"]);
    git(&frontend, ["switch", "master"]);

    git_vmr()
        .arg("-C")
        .arg(&frontend)
        .args(["switch", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to branch 'feature/auth'")
                .and(predicate::str::contains("(backend, frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&backend), "feature/auth");
    assert_eq!(current_branch(&frontend), "feature/auth");
}

#[test]
fn switch_create_shared_branch_across_multiple_child_repositories_deduplicates_success()

{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to a new branch 'feature/auth'")
                .and(predicate::str::contains("(backend, frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&backend), "feature/auth");
    assert_eq!(current_branch(&frontend), "feature/auth");
}

#[test]
fn switch_create_short_form_creates_and_switches()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "-c", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to a new branch 'feature/auth'")
                .and(predicate::str::contains("(backend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&backend), "feature/auth");
}

#[test]
fn switch_create_skips_non_git_children_and_empty_vmr_creates_in_root()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &[]);
    fs::create_dir(tmp.path().join("docs")).expect("failed to create docs dir");

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .success()
        .stdout(predicate::str::diff(
            "Switched to a new branch 'feature/auth'\n"
        ))
        .stderr(predicate::str::is_empty());

    // Arrange
    git(tmp.path(), ["switch", "master"]);
    git(tmp.path(), ["branch", "-D", "feature/auth"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);
    declare(tmp.path(), &["backend"]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Switched to a new branch 'feature/auth'")
                .and(predicate::str::contains("(backend)").not())
                .and(predicate::str::contains("docs").not())
        )
        .stderr(predicate::str::is_empty());

    // Assert
    assert_eq!(current_branch(&backend), "feature/auth");
}

#[test]
fn switch_create_existing_branch_fails_only_that_repository_and_still_attempts_others()

{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend", "tools"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    let tools = tmp.path().join("tools");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    setup_repo_with_initial_commit(&tools);
    create_branch(&backend, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .failure()
        .stdout(
            predicate::str::contains("Switched to a new branch 'feature/auth'")
                .and(predicate::str::contains("frontend"))
                .and(predicate::str::contains("tools"))
        )
        .stderr(predicate::str::contains(
            "fatal: a branch named 'feature/auth' already exists (backend)"
        ));

    assert_eq!(current_branch(&backend), "master");
    assert_eq!(current_branch(&frontend), "feature/auth");
    assert_eq!(current_branch(&tools), "feature/auth");
}

#[test]
fn switch_create_successes_are_not_rolled_back_after_failure()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "frontend"]);
    let backend = tmp.path().join("backend");
    let frontend = tmp.path().join("frontend");
    setup_repo_with_initial_commit(&backend);
    setup_repo_with_initial_commit(&frontend);
    create_branch(&backend, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "Switched to a new branch 'feature/auth'"
        ))
        .stderr(predicate::str::contains(
            "fatal: a branch named 'feature/auth' already exists (backend)"
        ));

    assert_eq!(current_branch(&backend), "master");
    assert_eq!(current_branch(&frontend), "feature/auth");
}

#[test]
fn switch_create_reports_multiple_failures_in_repository_name_order()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["alpha", "clean", "zeta"]);
    let alpha = tmp.path().join("alpha");
    let clean = tmp.path().join("clean");
    let zeta = tmp.path().join("zeta");
    setup_repo_with_initial_commit(&alpha);
    setup_repo_with_initial_commit(&clean);
    setup_repo_with_initial_commit(&zeta);
    create_branch(&alpha, "feature/auth");
    create_branch(&zeta, "feature/auth");

    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "--create", "feature/auth"])
        .assert()
        .failure()
        .stderr(predicate::str::starts_with(
            "fatal: a branch named 'feature/auth' already exists (alpha, zeta)\n"
        ));

    assert_eq!(current_branch(&alpha), "master");
    assert_eq!(current_branch(&zeta), "master");
}

#[test]
fn switch_runs_in_the_child_repos_the_target_branch_declares()
{
    // Arrange: only `feature` declares `api`, and only `master` `old`
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend", "old"]);
    for name in ["api", "backend", "old"]
    {
        let repo = tmp.path().join(name);
        setup_repo_with_initial_commit(&repo);
        create_branch(&repo, "feature");
    }
    git(tmp.path(), ["switch", "--quiet", "--create", "feature"]);
    declare(tmp.path(), &["api", "backend", "missing"]);
    git(tmp.path(), ["commit", "--quiet", "--all", "-m", "Change repos"]);
    git(tmp.path(), ["switch", "--quiet", "master"]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "feature"])
        .assert()
        .success()
        .stdout("Switched to branch 'feature'\n")
        .stderr(
            "warning: 'missing' declared in .gitvmr but not cloned; run 'git \
             vmr clone' to clone them\n"
        );

    // Assert
    assert_eq!(current_branch(tmp.path()), "feature");
    assert_eq!(current_branch(&tmp.path().join("api")), "feature");
    assert_eq!(current_branch(&tmp.path().join("backend")), "feature");
    assert_eq!(current_branch(&tmp.path().join("old")), "master");
}

#[test]
fn switch_to_a_branch_without_a_manifest_stops_after_the_root_repo()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &["backend"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);
    create_branch(&backend, "bare");
    git(tmp.path(), ["switch", "--quiet", "--create", "bare"]);
    git(tmp.path(), ["rm", "--quiet", ".gitvmr"]);
    git(tmp.path(), ["commit", "--quiet", "-m", "No manifest"]);
    git(tmp.path(), ["switch", "--quiet", "master"]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "bare"])
        .assert()
        .failure()
        .stdout("Switched to branch 'bare'\n")
        .stderr(
            "fatal: the root repo now has no .gitvmr manifest\n\
             no child repo was changed\n\
             hint: use 'git switch -' in the root repo to go back\n"
        );

    // Assert
    assert_eq!(current_branch(tmp.path()), "bare");
    assert_eq!(current_branch(&backend), "master");
}

#[test]
fn switch_never_overwrites_files_in_a_child_repo_with_the_root_repos()
{
    // Arrange: on `old`, the root repo tracks files where `backend` is now
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    init_vmr(tmp.path(), &[]);
    git(tmp.path(), ["switch", "--quiet", "--create", "old"]);
    write_commit(tmp.path(), "backend/README.md", "old\n", "Track backend");
    git(tmp.path(), ["switch", "--quiet", "master"]);
    declare(tmp.path(), &["backend"]);
    git(tmp.path(), ["commit", "--quiet", "--all", "-m", "Declare backend"]);
    let backend = tmp.path().join("backend");
    setup_repo_with_initial_commit(&backend);
    fs::write(backend.join("README.md"), "uncommitted\n")
        .expect("failed to write file");

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .args(["switch", "old"])
        .assert()
        .failure();

    // Assert
    assert_eq!(current_branch(tmp.path()), "master");
    assert_eq!(
        fs::read_to_string(backend.join("README.md")).unwrap(),
        "uncommitted\n"
    );
}
