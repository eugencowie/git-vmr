mod common;

use common::{
    TestVmr, commit_file, declare, git, git_command, git_output, git_vmr,
    init_repo, init_vmr, shown_dir, write_commit
};
use predicates::prelude::*;
use std::fs;
use std::path::Path;

fn branch_exists(path: &Path, branch: &str) -> bool
{
    git_command()
        .args(["rev-parse", "--verify", branch])
        .current_dir(path)
        .output()
        .expect("failed to run git")
        .status
        .success()
}

fn current_branch(path: &Path) -> String
{
    let output = git_command()
        .args(["branch", "--show-current"])
        .current_dir(path)
        .output()
        .expect("failed to run git");
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn head_short(path: &Path) -> String
{
    let output = git_command()
        .args(["rev-parse", "--short=8", "HEAD"])
        .current_dir(path)
        .output()
        .expect("failed to run git");
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn count_occurrences(haystack: &str, needle: &str) -> usize
{
    haystack.match_indices(needle).count()
}

#[cfg(not(windows))]
fn listed_path(path: &Path) -> String
{
    path.display().to_string()
}

#[cfg(windows)]
fn listed_path(path: &Path) -> String
{
    let path = path
        .canonicalize()
        .expect("worktree list fixture path should exist")
        .display()
        .to_string()
        .replace('\\', "/");

    if let Some(path) = path.strip_prefix("//?/UNC/")
    {
        format!("//{path}")
    }
    else
    {
        path.strip_prefix("//?/").unwrap_or(&path).to_owned()
    }
}

fn add_worktrees(vmr: &Path)
{
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();
}

/// Asserts that `root` is a VMR root whose repos all work: git finds each one
/// where it is, on a branch, and git-vmr covers them together.
fn assert_worktree_root(root: &Path, children: &[&str])
{
    for path in children.iter().map(|child| root.join(child))
    {
        assert_eq!(git_output(&path, ["rev-parse", "--show-prefix"]), "");
        assert!(!current_branch(&path).is_empty());
    }
    git_vmr()
        .current_dir(root)
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("nothing to commit"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_list_lists_main_aggregate_for_multiple_child_repositories()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains(format!("{} [master]", listed_path(vmr)))
                .and(predicate::str::contains("backend").not())
                .and(predicate::str::contains("frontend").not())
        )
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_without_subcommand_matches_worktree_list()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();

    let list = git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .output()
        .expect("failed to run git-vmr worktree list");
    let bare = git_vmr()
        .current_dir(vmr)
        .args(["worktree"])
        .output()
        .expect("failed to run git-vmr worktree");

    assert_eq!(bare.status, list.status);
    assert_eq!(bare.stdout, list.stdout);
    assert_eq!(bare.stderr, list.stderr);
}

#[test]
fn worktree_list_lists_linked_aggregate_and_skips_non_git_children()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    fs::create_dir(vmr.join("docs")).expect("failed to create docs dir");
    add_worktrees(vmr);
    let wt = fixture.sibling("wt");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains(format!("{} [wt]", listed_path(&wt)))
                .and(predicate::str::contains("docs").not())
        )
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_list_reports_shared_branch_with_different_child_heads_once()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    let wt = fixture.sibling("wt");

    write_commit(
        &wt.join("backend"),
        "backend.txt",
        "backend\n",
        "backend.txt"
    );
    let backend_head = head_short(&wt.join("backend"));
    let frontend_head = head_short(&wt.join("frontend"));
    let listed_wt = listed_path(&wt);
    assert_ne!(backend_head, frontend_head);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(predicate::function(move |stdout: &str| {
            count_occurrences(stdout, &format!("{listed_wt} [wt]")) == 1
                && !stdout.contains(&backend_head)
                && !stdout.contains(&frontend_head)
        }))
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_list_omits_unmarked_and_arbitrary_child_worktrees()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();

    git(&vmr.join("backend"), ["worktree", "add", "../../scratch/backend"]);
    git(&vmr.join("backend"), ["worktree", "add", "../../backend-only"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("scratch")
                .not()
                .and(predicate::str::contains("backend-only").not())
        )
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_list_reports_mixed_detached_partial_and_sorted_output()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["alpha", "tools", "zeta"]);
    let vmr = fixture.path();
    git(vmr, ["worktree", "add", "../alpha-wt"]);
    git(vmr, ["worktree", "add", "../zeta-wt"]);
    git(&vmr.join("zeta"), ["worktree", "add", "../../zeta-wt/zeta"]);
    git(&vmr.join("alpha"), ["worktree", "add", "../../zeta-wt/alpha"]);
    git(&vmr.join("tools"), ["worktree", "add", "../../alpha-wt/tools"]);
    git(&fixture.sibling("zeta-wt/alpha"), ["checkout", "-b", "alpha-topic"]);
    git(&fixture.sibling("zeta-wt/zeta"), ["checkout", "--detach"]);
    let zeta_head = head_short(&fixture.sibling("zeta-wt/zeta"));

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(predicate::function(move |stdout: &str| {
            let alpha_wt = listed_path(&fixture.sibling("alpha-wt"));
            let zeta_wt = listed_path(&fixture.sibling("zeta-wt"));

            count_occurrences(stdout, &alpha_wt) == 1
                && count_occurrences(stdout, &zeta_wt) == 1
                && stdout.contains("[alpha-wt] (.)")
                && stdout.contains("[tools] (tools)")
                && stdout.contains("[zeta-wt] (.)")
                && stdout.contains("[alpha-topic] (alpha)")
                && stdout
                    .contains(&format!("{zeta_head} (detached HEAD) (zeta)"))
        }))
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_list_uses_child_working_dir_and_global_c()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr.join("frontend"))
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(listed_path(vmr)))
        .stderr(predicate::str::is_empty());

    git_vmr()
        .current_dir(vmr.parent().unwrap())
        .args([
            "-C",
            vmr.join("frontend").to_str().unwrap(),
            "worktree",
            "list"
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(listed_path(vmr)))
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_add_creates_child_worktrees_on_inferred_branch()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Preparing worktree (new branch 'wt')")
                .and(predicate::str::contains("(backend, frontend)").not())
                .and(predicate::str::contains("(backend)").not())
                .and(predicate::str::contains("(frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&tmp.path().join("wt/backend")), "wt");
    assert_eq!(current_branch(&tmp.path().join("wt/frontend")), "wt");
}

#[test]
fn worktree_add_checks_out_existing_local_inferred_branch()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    git(vmr, ["branch", "wt"]);
    git(&backend, ["branch", "wt"]);
    git(&frontend, ["branch", "wt"]);
    write_commit(&backend, "after-wt.txt", "backend\n", "after-wt.txt");
    write_commit(&frontend, "after-wt.txt", "frontend\n", "after-wt.txt");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Preparing worktree (checking out 'wt')")
                .and(predicate::str::contains("(backend, frontend)").not())
                .and(predicate::str::contains("(backend)").not())
                .and(predicate::str::contains("(frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&fixture.sibling("wt/backend")), "wt");
    assert_eq!(current_branch(&fixture.sibling("wt/frontend")), "wt");
    assert!(!fixture.sibling("wt/backend/after-wt.txt").exists());
    assert!(!fixture.sibling("wt/frontend/after-wt.txt").exists());
}

#[test]
fn worktree_add_mixes_existing_and_created_inferred_branch()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    git(&backend, ["branch", "wt"]);
    write_commit(&backend, "after-wt.txt", "backend\n", "after-wt.txt");
    write_commit(&frontend, "after-wt.txt", "frontend\n", "after-wt.txt");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains(
                "Preparing worktree (checking out 'wt') (backend)"
            )
            .and(predicate::str::contains(
                "Preparing worktree (new branch 'wt') (., frontend)"
            ))
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&fixture.sibling("wt/backend")), "wt");
    assert_eq!(current_branch(&fixture.sibling("wt/frontend")), "wt");
    assert!(!fixture.sibling("wt/backend/after-wt.txt").exists());
    assert!(fixture.sibling("wt/frontend/after-wt.txt").exists());
}

#[test]
fn worktree_add_explicit_branch_creates_child_worktrees_on_requested_branch()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "-b", "feature/auth", "../wt"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains(
                "Preparing worktree (new branch 'feature/auth')"
            )
            .and(predicate::str::contains("(backend, frontend)").not())
            .and(predicate::str::contains("(backend)").not())
            .and(predicate::str::contains("(frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&tmp.path().join("wt/backend")), "feature/auth");
    assert_eq!(current_branch(&tmp.path().join("wt/frontend")), "feature/auth");
    assert!(!branch_exists(&backend, "wt"));
    assert!(!branch_exists(&frontend, "wt"));
}

#[test]
fn worktree_add_explicit_branch_uses_commit_ish_as_start_point()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    let backend = fixture.repo("backend");
    let frontend = fixture.repo("frontend");
    git(vmr, ["branch", "main"]);
    git(&backend, ["branch", "main"]);
    git(&frontend, ["branch", "main"]);
    write_commit(&backend, "after-main.txt", "backend\n", "after-main.txt");
    write_commit(&frontend, "after-main.txt", "frontend\n", "after-main.txt");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "-b", "feature/auth", "../wt", "main"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains(
                "Preparing worktree (new branch 'feature/auth')"
            )
            .and(predicate::str::contains("(backend, frontend)").not())
            .and(predicate::str::contains("(backend)").not())
            .and(predicate::str::contains("(frontend)").not())
        )
        .stderr(predicate::str::is_empty());

    assert_eq!(current_branch(&fixture.sibling("wt/backend")), "feature/auth");
    assert_eq!(current_branch(&fixture.sibling("wt/frontend")), "feature/auth");
    assert!(!fixture.sibling("wt/backend/after-main.txt").exists());
    assert!(!fixture.sibling("wt/frontend/after-main.txt").exists());
}

#[test]
fn worktree_add_skips_non_git_child_directories()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    fs::create_dir(vmr.join("docs")).expect("failed to create docs dir");
    let backend = vmr.join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Preparing worktree (new branch 'wt')")
                .and(predicate::str::contains("(backend)").not())
                .and(predicate::str::contains("docs").not())
        )
        .stderr(predicate::str::is_empty());

    assert!(tmp.path().join("wt/backend").exists());
    assert!(!tmp.path().join("wt/docs").exists());
}

#[test]
fn worktree_add_explicit_branch_creation_failures_are_reported_per_repository()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");
    git(&backend, ["branch", "feature/auth"]);
    git(&frontend, ["branch", "feature/auth"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "-b", "feature/auth", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "Preparing worktree (new branch 'feature/auth') (.)"
        ))
        .stderr(predicate::str::contains(
            "fatal: a branch named 'feature/auth' already exists \
                 (backend, frontend)"
        ));

    assert!(!tmp.path().join("wt/backend").exists());
    assert!(!tmp.path().join("wt/frontend").exists());
}

#[test]
fn worktree_add_existing_inferred_branch_checked_out_elsewhere_fails()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    let backend = vmr.join("backend");
    git(&backend, ["branch", "wt"]);
    let occupied = fixture.sibling("occupied-backend");
    git(&backend, ["worktree", "add", occupied.to_str().unwrap(), "wt"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "Preparing worktree (new branch 'wt') (.)"
        ))
        .stderr(
            predicate::str::contains("fatal: 'wt' is already used by worktree")
                .and(predicate::str::contains("(backend)"))
        );

    assert!(!fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_add_bad_inferred_branch_ref_does_not_skip_remaining_repos()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    fs::write(vmr.join("backend/.git/refs/heads/wt"), "not-a-sha\n")
        .expect("failed to corrupt branch ref");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("frontend"))
        .stderr(
            predicate::str::contains("failed to check 'refs/heads/wt'")
                .and(predicate::str::contains("backend"))
        );

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(fixture.sibling("wt/frontend").exists());
    assert_eq!(current_branch(&fixture.sibling("wt/frontend")), "wt");
}

#[test]
fn worktree_add_explicit_checked_out_branch_fails_without_creating_inferred_branch()

{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt", "master"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            predicate::str::contains(
                "fatal: 'master' is already used by worktree"
            )
            .and(predicate::str::contains("(.)"))
        );

    assert!(!tmp.path().join("wt").exists());
    assert!(!branch_exists(&backend, "wt"));
    assert!(!branch_exists(&frontend, "wt"));
}

#[test]
fn worktree_add_leaves_child_repos_alone_when_the_root_repo_fails()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");

    // Act
    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt", "new"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("fatal: invalid reference: new (.)"));

    // Assert
    assert!(!tmp.path().join("wt").exists());
    assert!(!branch_exists(&backend, "wt"));
    assert!(!branch_exists(&frontend, "wt"));
}

#[test]
fn worktree_add_best_effort_keeps_successful_child_worktrees()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend", "tools"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    let tools = vmr.join("tools");
    init_repo(&backend);
    init_repo(&frontend);
    init_repo(&tools);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");
    commit_file(&tools, "README.md");
    git(&backend, ["branch", "wt"]);
    let occupied = tmp.path().join("occupied-backend");
    git(&backend, ["worktree", "add", occupied.to_str().unwrap(), "wt"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .failure()
        .stdout(
            predicate::str::contains("frontend")
                .and(predicate::str::contains("tools"))
                .and(predicate::str::contains("backend").not())
        )
        .stderr(predicate::str::contains(
            "fatal: 'wt' is already used by worktree"
        ));

    assert!(!tmp.path().join("wt/backend").exists());
    assert!(tmp.path().join("wt/frontend").exists());
    assert!(tmp.path().join("wt/tools").exists());
}

#[test]
fn worktree_add_makes_a_vmr_root_that_commands_find_from_a_child_worktree()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend"]);
    let backend = vmr.join("backend");
    init_repo(&backend);
    commit_file(&backend, "README.md");

    // Act
    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();

    // Assert
    assert!(tmp.path().join("wt/.gitvmr").exists());
    git_vmr()
        .current_dir(tmp.path().join("wt/backend"))
        .arg("status")
        .assert()
        .success()
        .stdout(predicate::str::contains("On branch wt"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn worktree_add_uses_nested_working_dir_and_global_c_for_relative_target()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["backend", "frontend"]);
    let backend = vmr.join("backend");
    let frontend = vmr.join("frontend");
    init_repo(&backend);
    init_repo(&frontend);
    commit_file(&backend, "README.md");
    commit_file(&frontend, "README.md");

    git_vmr()
        .current_dir(&frontend)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();

    assert!(vmr.join("wt/backend").exists());
    assert!(vmr.join("wt/frontend").exists());

    git_vmr()
        .arg("-C")
        .arg(&frontend)
        .args(["worktree", "add", "../wt-c"])
        .assert()
        .success();

    assert!(vmr.join("wt-c/backend").exists());
    assert!(vmr.join("wt-c/frontend").exists());
}

#[test]
fn worktree_add_reports_failures_in_repository_name_order()
{
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let vmr = tmp.path().join("vmr");
    fs::create_dir(&vmr).expect("failed to create vmr dir");
    init_vmr(&vmr, &["alpha", "has-ref", "zeta"]);
    let alpha = vmr.join("alpha");
    let has_ref = vmr.join("has-ref");
    let zeta = vmr.join("zeta");
    init_repo(&alpha);
    init_repo(&has_ref);
    init_repo(&zeta);
    commit_file(&alpha, "README.md");
    commit_file(&has_ref, "README.md");
    commit_file(&zeta, "README.md");
    git(&vmr, ["branch", "new"]);
    git(&has_ref, ["branch", "new"]);

    git_vmr()
        .current_dir(&vmr)
        .args(["worktree", "add", "../wt", "new"])
        .assert()
        .failure()
        .stderr(predicate::str::starts_with(
            "fatal: invalid reference: new (alpha, zeta)\n"
        ));
}

#[test]
fn worktree_remove_removes_child_worktrees()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
}

#[test]
fn worktree_remove_rm_alias_removes_child_worktrees()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "rm", "../wt"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
}

#[test]
fn worktree_remove_skips_non_git_child_directories()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    fs::create_dir(vmr.join("docs")).expect("failed to create docs dir");
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/docs").exists());
}

#[test]
fn worktree_remove_dirty_child_fails_without_force_and_reports_repository()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            predicate::str::contains("fatal:")
                .and(predicate::str::contains("(backend)"))
        );

    assert!(fixture.sibling("wt/backend").exists());
    assert!(fixture.sibling("wt/.gitvmr").exists());
}

#[test]
fn worktree_remove_force_removes_dirty_child()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--force", "../wt"])
        .assert()
        .success();

    assert!(!fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_remove_double_force_removes_locked_child()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&vmr.join("backend"), ["worktree", "lock", "../../wt/backend"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--force", "--force", "../wt"])
        .assert()
        .success();

    assert!(!fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_remove_repeated_short_force_removes_locked_child()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&vmr.join("backend"), ["worktree", "lock", "../../wt/backend"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-ff", "../wt"])
        .assert()
        .success();

    assert!(!fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_remove_best_effort_keeps_successful_removals()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend", "tools"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("(backend)"));

    assert!(fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
    assert!(!fixture.sibling("wt/tools").exists());
}

#[test]
fn worktree_remove_removes_the_worktree_root_directory()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .success();

    // Assert
    assert!(!fixture.sibling("wt/.gitvmr").exists());
    assert!(!fixture.sibling("wt").exists());
}

#[test]
fn worktree_remove_delete_removes_child_worktrees_and_branches()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted branch wt"))
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
    assert!(!branch_exists(vmr, "wt"));
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
    assert!(!branch_exists(&vmr.join("frontend"), "wt"));
}

#[test]
fn worktree_remove_delete_uses_actual_child_worktree_branch()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "-b", "feature/auth", "../wt"])
        .assert()
        .success();

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted branch feature/auth"))
        .stderr(predicate::str::is_empty());

    assert!(!branch_exists(&vmr.join("backend"), "feature/auth"));
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_force_delete_deletes_unmerged_branch()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    write_commit(
        &fixture.sibling("wt/backend"),
        "topic.txt",
        "topic\n",
        "topic.txt"
    );

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted branch wt"))
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_force_and_force_delete_removes_dirty_worktree_and_unmerged_branch()

{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    write_commit(
        &fixture.sibling("wt/backend"),
        "topic.txt",
        "topic\n",
        "topic.txt"
    );
    fs::write(fixture.sibling("wt/backend/dirty.txt"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--force", "-D", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted branch wt"))
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_force_delete_uses_actual_child_worktree_branch()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "-b", "feature/auth", "../wt"])
        .assert()
        .success();
    write_commit(
        &fixture.sibling("wt/backend"),
        "topic.txt",
        "topic\n",
        "topic.txt"
    );

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted branch feature/auth"))
        .stderr(predicate::str::is_empty());

    assert!(!branch_exists(&vmr.join("backend"), "feature/auth"));
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_delete_skips_detached_child_worktree()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&fixture.sibling("wt/backend"), ["checkout", "--detach"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .success()
        .stdout("Deleted branch wt (.)\n")
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_force_delete_skips_detached_child_worktree()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&fixture.sibling("wt/backend"), ["checkout", "--detach"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .success()
        .stdout("Deleted branch wt (.)\n")
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_delete_skips_branch_for_failed_child_removal()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Deleted branch wt (frontend)"))
        .stderr(predicate::str::contains("(backend)"));

    assert!(fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
    assert!(!branch_exists(&vmr.join("frontend"), "wt"));
}

#[test]
fn worktree_remove_force_delete_skips_branch_for_failed_child_removal()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Deleted branch wt (frontend)"))
        .stderr(predicate::str::contains("(backend)"));

    assert!(fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
    assert!(!branch_exists(&vmr.join("frontend"), "wt"));
}

#[test]
fn worktree_remove_delete_failure_cleans_worktree_root()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    write_commit(
        &fixture.sibling("wt/backend"),
        "topic.txt",
        "topic\n",
        "topic.txt"
    );

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .failure()
        .stdout("Deleted branch wt (.)\n")
        .stderr(
            predicate::str::contains("branch 'wt'")
                .and(predicate::str::contains("(backend)"))
        );

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/.gitvmr").exists());
    assert!(!fixture.sibling("wt").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_force_delete_does_not_force_delete_unmerged_branch()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    write_commit(
        &fixture.sibling("wt/backend"),
        "README.md",
        "dirty\n",
        "topic"
    );

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--force", "--delete", "../wt"])
        .assert()
        .failure()
        .stdout("Deleted branch wt (.)\n")
        .stderr(
            predicate::str::contains("branch 'wt'")
                .and(predicate::str::contains("(backend)"))
        );

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_remove_delete_reports_branch_failures_in_repository_name_order()
{
    // The middle repo stays merged, so the failure group does not cover
    // the whole scope and the suffix names the failing repos.
    let fixture = TestVmr::with_repos(&["alpha", "mid", "zeta"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    write_commit(
        &fixture.sibling("wt/alpha"),
        "topic.txt",
        "alpha\n",
        "topic.txt"
    );
    write_commit(
        &fixture.sibling("wt/zeta"),
        "topic.txt",
        "zeta\n",
        "topic.txt"
    );

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--delete", "../wt"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("Deleted branch wt (mid, .)"))
        .stderr(predicate::str::contains("(alpha, zeta)"));
}

#[test]
fn worktree_remove_partial_failure_keeps_the_worktree_root()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .failure();

    // Assert
    assert!(fixture.sibling("wt/.gitvmr").exists());
    assert!(fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
}

#[test]
fn worktree_remove_uses_nested_working_dir_and_global_c_for_relative_target()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr.join("frontend"))
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();
    git_vmr()
        .current_dir(vmr.join("frontend"))
        .args(["worktree", "remove", "../wt"])
        .assert()
        .success();
    assert!(!vmr.join("wt/backend").exists());
    assert!(!vmr.join("wt/frontend").exists());

    git_vmr()
        .arg("-C")
        .arg(vmr.join("frontend"))
        .args(["worktree", "add", "../wt-c"])
        .assert()
        .success();
    git_vmr()
        .arg("-C")
        .arg(vmr.join("frontend"))
        .args(["worktree", "remove", "../wt-c"])
        .assert()
        .success();
    assert!(!vmr.join("wt-c/backend").exists());
    assert!(!vmr.join("wt-c/frontend").exists());
}

#[test]
fn worktree_remove_and_move_refuse_what_is_not_a_worktree_root()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    git(&vmr.join("backend"), ["worktree", "add", "../../backend-only"]);

    for (target, message) in [
        ("../missing", "is not a worktree root"),
        ("../backend-only", "is not a worktree root"),
        ("backend", "is not a worktree root"),
        (".", "is the main VMR root")
    ]
    {
        for args in [vec!["worktree", "remove", "-f", "-f", target], vec![
            "worktree", "move", "-f", "-f", target, "../moved",
        ]]
        {
            // Act + Assert
            git_vmr()
                .current_dir(vmr)
                .args(args)
                .assert()
                .failure()
                .stdout(predicate::str::is_empty())
                .stderr(
                    predicate::str::starts_with("fatal:")
                        .and(predicate::str::contains(message))
                );
        }
    }
    assert!(fixture.sibling("backend-only/README.md").exists());
    assert!(!fixture.sibling("moved").exists());
}

#[test]
fn worktree_move_moves_child_worktrees()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());
    assert!(fixture.sibling("moved/backend").exists());
    assert!(fixture.sibling("moved/frontend").exists());
}

#[test]
fn worktree_move_skips_non_git_child_directories()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    fs::create_dir(vmr.join("docs")).expect("failed to create docs dir");
    add_worktrees(vmr);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    assert!(fixture.sibling("moved/backend").exists());
    assert!(!fixture.sibling("moved/docs").exists());
}

#[test]
fn worktree_move_locked_child_fails_without_force_and_reports_repository()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&vmr.join("backend"), ["worktree", "lock", "../../wt/backend"]);

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            predicate::str::contains("fatal:")
                .and(predicate::str::contains("(backend)").not())
        );

    assert!(fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_move_dirty_child_is_delegated_to_git()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success();

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(fixture.sibling("moved/backend").exists());
}

#[test]
fn worktree_move_force_moves_dirty_child()
{
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/backend/README.md"), "dirty\n")
        .expect("failed to dirty worktree");

    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "--force", "../wt", "../moved"])
        .assert()
        .success();

    assert!(!fixture.sibling("wt/backend").exists());
    assert!(fixture.sibling("moved/backend").exists());
}

#[test]
fn worktree_move_moves_nothing_when_a_child_worktree_is_locked()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(&vmr.join("backend"), ["worktree", "lock", "../../wt/backend"]);

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "-f", "../wt", "../moved"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("child worktree 'backend' is locked"));
    assert!(fixture.sibling("wt/frontend").exists());
    assert!(!fixture.sibling("moved").exists());

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "-f", "-f", "../wt", "../moved"])
        .assert()
        .success();
    assert_worktree_root(&fixture.sibling("moved"), &["backend", "frontend"]);
}

#[test]
fn worktree_move_moves_the_worktree_root_directory()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success();

    // Assert
    assert!(!fixture.sibling("wt/.gitvmr").exists());
    assert!(!fixture.sibling("wt").exists());
    assert!(fixture.sibling("moved/.gitvmr").exists());
}

#[test]
fn worktree_move_uses_nested_working_dir_and_global_c_for_relative_paths()
{
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();

    git_vmr()
        .current_dir(vmr.join("frontend"))
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();
    git_vmr()
        .current_dir(vmr.join("frontend"))
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success();
    assert!(vmr.join("moved/backend").exists());
    assert!(vmr.join("moved/frontend").exists());

    git_vmr()
        .arg("-C")
        .arg(vmr.join("frontend"))
        .args(["worktree", "move", "../moved", "../moved-c"])
        .assert()
        .success();
    assert!(vmr.join("moved-c/backend").exists());
    assert!(vmr.join("moved-c/frontend").exists());
}

#[test]
fn worktree_add_follows_the_manifest_it_checks_out()
{
    // Arrange: the branch moves one child repo, drops one and adds one
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    git(vmr, ["checkout", "--quiet", "-b", "other"]);
    fs::write(
        vmr.join(".gitvmr"),
        "[repo.backend]\npath = \"server\"\n\n[repo.new]\npath = \"new\"\n"
    )
    .expect("failed to write manifest");
    git(vmr, ["commit", "--quiet", "-am", "Change child repos"]);
    git(vmr, ["checkout", "--quiet", "master"]);

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "-b", "wt", "../wt", "other"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid reference: other (server)"));
    assert!(!fixture.sibling("wt/server").exists());
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .success();
    git(vmr, ["branch", "wt", "other"]);

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt"])
        .assert()
        .success()
        .stdout(predicate::str::contains("not cloned (new)"));
    assert_eq!(current_branch(&fixture.sibling("wt/server")), "wt");
    assert!(!fixture.sibling("wt/backend").exists());
    assert!(!fixture.sibling("wt/frontend").exists());

    // Act + Assert: a worktree of a repo that has moved is still found
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-D", "../wt"])
        .assert()
        .stderr(predicate::str::contains("(server)").not());
    assert!(!fixture.sibling("wt").exists());
    assert!(!branch_exists(&vmr.join("backend"), "wt"));
}

#[test]
fn worktree_add_fails_after_the_root_repo_without_a_manifest()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    git(vmr, ["checkout", "--quiet", "--orphan", "bare"]);
    git(vmr, ["rm", "--quiet", "--cached", ".gitvmr"]);
    git(vmr, ["commit", "--quiet", "-m", "No manifest"]);
    git(vmr, ["checkout", "--quiet", "--force", "master"]);

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../bare"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("it has no .gitvmr manifest"));
    assert!(fixture.sibling("bare").exists());
    assert!(!fixture.sibling("bare/backend").exists());
}

#[test]
fn worktree_commands_run_from_inside_a_worktree_root()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    add_worktrees(fixture.path());
    let wt = fixture.sibling("wt");

    // Act
    git_vmr()
        .current_dir(wt.join("backend"))
        .args(["worktree", "add", "../../second"])
        .assert()
        .success();

    // Assert
    assert_worktree_root(&fixture.sibling("second"), &["backend"]);
    git_vmr()
        .current_dir(&wt)
        .args(["worktree", "list"])
        .assert()
        .success()
        .stdout(format!(
            "{} [second]\n{} [master]\n{} [wt]\n",
            listed_path(&shown_dir(&fixture.sibling("second"))),
            listed_path(&shown_dir(fixture.path())),
            listed_path(&shown_dir(&wt))
        ));

    // Act + Assert
    git_vmr()
        .current_dir(&wt)
        .args(["worktree", "move", "../second", "../third"])
        .assert()
        .success();
    assert_worktree_root(&fixture.sibling("third"), &["backend"]);
    git_vmr()
        .current_dir(&wt)
        .args(["worktree", "remove", "../third"])
        .assert()
        .success();
    assert!(!fixture.sibling("third").exists());
}

#[test]
fn worktree_remove_refuses_a_dirty_worktree_root_before_removing_anything()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::write(fixture.sibling("wt/notes.txt"), "notes\n")
        .expect("failed to dirty worktree root");

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../wt"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("use --force to delete it"));
    assert!(fixture.sibling("wt/backend").exists());

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "--force", "../wt"])
        .assert()
        .success();
    assert!(!fixture.sibling("wt").exists());
}

#[test]
fn worktree_remove_refuses_a_locked_worktree_root_before_removing_anything()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(vmr, ["worktree", "lock", "../wt"]);

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-f", "../wt"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is locked"));
    assert!(fixture.sibling("wt/backend").exists());

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-f", "-f", "../wt"])
        .assert()
        .success();
    assert!(!fixture.sibling("wt").exists());
}

#[test]
fn worktree_remove_refuses_to_delete_a_repo_of_its_own()
{
    // Arrange: git would delete an ignored repo along with the worktree root
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    let clone = fixture.sibling("wt/frontend");
    git(&vmr.join("frontend"), ["worktree", "remove", clone.to_str().unwrap()]);
    init_repo(&clone);
    commit_file(&clone, "only-copy.txt");

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-f", "-f", "../wt"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is a repo of its own"));
    assert!(clone.join("only-copy.txt").exists());
    assert!(fixture.sibling("wt/backend").exists());
}

#[test]
fn worktree_remove_and_move_refuse_a_root_holding_another()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../wt/inner"])
        .assert()
        .success();

    for args in [vec!["remove", "-f", "../wt"], vec!["move", "../wt", "../new"]]
    {
        // Act + Assert
        git_vmr()
            .current_dir(vmr)
            .arg("worktree")
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "holds another worktree root, 'inner'"
            ));
    }
    assert_worktree_root(&fixture.sibling("wt/inner"), &["backend"]);
}

#[test]
fn worktree_remove_and_move_accept_a_missing_child_worktree()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend", "frontend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::remove_dir_all(fixture.sibling("wt/backend"))
        .expect("failed to delete child worktree");

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());
    assert!(fixture.sibling("moved/frontend").exists());

    // Act + Assert
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "../moved"])
        .assert()
        .success();
    assert!(!fixture.sibling("moved").exists());
}

#[test]
fn worktree_remove_accepts_a_missing_worktree_root()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::remove_dir_all(fixture.sibling("wt"))
        .expect("failed to delete worktree root");

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "remove", "-d", "../wt"])
        .assert()
        .success();

    // Assert
    for repo in [vmr, &vmr.join("backend")]
    {
        assert!(!branch_exists(repo, "wt"));
        assert!(!git_output(repo, ["worktree", "list"]).contains("[wt]"));
    }
}

#[test]
fn worktree_move_moves_into_an_existing_directory()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::create_dir(fixture.sibling("dir")).expect("failed to create dir");

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../dir"])
        .assert()
        .success();

    // Assert
    assert_worktree_root(&fixture.sibling("dir/wt"), &["backend"]);
}

#[test]
fn worktree_move_finishes_an_interrupted_move()
{
    // Arrange: the child worktrees' records still name the old location
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    git(vmr, ["worktree", "move", "../wt", "../moved"]);

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../moved"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    // Assert
    assert_worktree_root(&fixture.sibling("moved"), &["backend"]);
    assert!(
        !git_output(&vmr.join("backend"), ["worktree", "list"])
            .contains("prunable")
    );
}

#[test]
fn add_all_leaves_out_a_worktree_root_inside_the_vmr()
{
    // Arrange
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "inner"])
        .assert()
        .success();
    let manifest = fs::read_to_string(vmr.join(".gitvmr")).unwrap();

    // Act
    git_vmr().current_dir(vmr).args(["add", "-A"]).assert().success();

    // Assert
    assert_eq!(fs::read_to_string(vmr.join(".gitvmr")).unwrap(), manifest);
    assert_eq!(git_output(vmr, ["diff", "--cached", "--name-only"]), "");
}

#[test]
fn worktree_add_starts_from_the_worktree_root_it_runs_in()
{
    // Arrange: `wt` is ahead of the main root in every member repo
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    let wt = fixture.sibling("wt");
    write_commit(&wt, "new.md", "new\n", "new");
    write_commit(&wt.join("backend"), "new.md", "new\n", "new");

    for args in [["worktree", "add", "../second"].as_slice(), &[
        "worktree", "add", "-b", "third", "../third", "HEAD"
    ]]
    {
        // Act
        git_vmr().current_dir(&wt).args(args).assert().success();
    }

    // Assert
    for root in ["second", "third"]
    {
        assert!(fixture.sibling(root).join("new.md").exists(), "{root}");
        assert!(
            fixture.sibling(root).join("backend/new.md").exists(),
            "{root}"
        );
    }
}

#[test]
fn worktree_add_uses_a_repo_on_disk_that_only_the_target_declares()
{
    // Arrange: `api` is in the main root, but only `feature` declares it
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    init_repo(&vmr.join("api"));
    commit_file(&vmr.join("api"), "README.md");
    git(vmr, ["switch", "--quiet", "--create", "feature"]);
    declare(vmr, &["api", "backend"]);
    git(vmr, ["commit", "--quiet", "--all", "-m", "Declare api"]);
    git(vmr, ["switch", "--quiet", "master"]);

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "add", "../feature"])
        .assert()
        .success()
        .stdout(predicate::str::contains("not cloned").not());

    // Assert
    assert_worktree_root(&fixture.sibling("feature"), &["api", "backend"]);
}

#[test]
fn worktree_move_finishes_an_interrupted_move_into_a_directory()
{
    // Arrange: the child worktrees' records still name the old location
    let fixture = TestVmr::with_repos(&["backend"]);
    let vmr = fixture.path();
    add_worktrees(vmr);
    fs::create_dir(fixture.sibling("dir")).expect("failed to create dir");
    git(vmr, ["worktree", "move", "../wt", "../dir"]);

    // Act
    git_vmr()
        .current_dir(vmr)
        .args(["worktree", "move", "../wt", "../dir"])
        .assert()
        .success()
        .stderr(predicate::str::is_empty());

    // Assert
    assert_worktree_root(&fixture.sibling("dir/wt"), &["backend"]);
    assert!(
        !git_output(&vmr.join("backend"), ["worktree", "list"])
            .contains("prunable")
    );
}
