mod common;

use common::{
    TestVmr, commit_file, declare, git, git_output, git_vmr, init_repo,
    write_commit
};
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

/// Makes `remote/<name>` a repo with one commit for each of `names`, to
/// clone child repos from.
fn child_sources(remote: &Path, names: &[&str])
{
    // Make each repo with one commit
    for name in names
    {
        let repo = remote.join(name);
        init_repo(&repo);
        commit_file(&repo, "README.md");
    }
}

/// Makes `remote/vmr` a root repo to clone from, its committed manifest
/// declaring `repos` as (path, URL) pairs and its `.gitignore` ignoring
/// them.
fn root_source(remote: &Path, repos: &[(&str, &str)]) -> PathBuf
{
    // Make a root repo
    let root = remote.join("vmr");
    init_repo(&root);

    // Declare child repos and commit the declarations
    let manifest = repos
        .iter()
        .map(|(path, url)| {
            format!("[repo.{path}]\npath = \"{path}\"\nurl = '{url}'\n")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let gitignore =
        repos.iter().map(|(path, _)| format!("/{path}/\n")).collect::<String>();
    fs::write(root.join(".gitvmr"), manifest)
        .expect("failed to write manifest");
    fs::write(root.join(".gitignore"), gitignore)
        .expect("failed to write .gitignore");
    git(&root, ["add", ".gitvmr", ".gitignore"]);
    git(&root, ["commit", "--quiet", "-m", "Declare child repos"]);

    root
}

/// A remote holding a root repo that declares `backend` by a relative URL
/// and `frontend` by an absolute one, and both child repos.
fn remote_vmr(tmp: &Path) -> PathBuf
{
    // Make child repo sources
    let remote = tmp.join("remote");
    fs::create_dir(&remote).expect("failed to create remote dir");
    child_sources(&remote, &["backend", "frontend"]);

    // Make a root repo source declaring them
    let frontend = remote.join("frontend").display().to_string();
    root_source(&remote, &[("backend", "../backend"), ("frontend", &frontend)])
}

/// An empty directory to clone into.
fn clone_dir(tmp: &Path) -> PathBuf
{
    let dir = tmp.join("clones");
    fs::create_dir(&dir).expect("failed to create clone dir");
    dir
}

#[test]
fn clone_clones_the_root_repo_then_every_declared_child_repo()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = remote_vmr(tmp.path());
    let clones = clone_dir(tmp.path());

    // Act + Assert: clone
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .success()
        .stdout("Cloned (backend, frontend)\n")
        .stderr(predicate::str::contains("Cloning into 'copy'"));
    let copy = clones.join("copy");
    assert!(copy.join(".gitvmr").is_file());
    assert!(copy.join("backend/README.md").is_file());
    assert!(copy.join("frontend/README.md").is_file());

    // Act + Assert: the clone is a VMR with nothing to warn about
    git_vmr()
        .current_dir(&copy)
        .arg("status")
        .assert()
        .success()
        .stdout("On branch master\n\nnothing to commit, working tree clean\n")
        .stderr(predicate::str::is_empty());
}

#[test]
fn clone_uses_git_inferred_destination()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = remote_vmr(tmp.path());
    let clones = clone_dir(tmp.path());

    // Act
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg(&source)
        .assert()
        .success()
        .stderr(predicate::str::contains("Cloning into 'vmr'"));

    // Assert
    assert!(clones.join("vmr/.gitvmr").is_file());
    assert!(clones.join("vmr/backend/README.md").is_file());
}

#[test]
fn clone_destination_is_relative_to_working_dir_argument()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = remote_vmr(tmp.path());
    let clones = clone_dir(tmp.path());
    let base = clones.join("base");
    fs::create_dir(&base).expect("failed to create base");

    // Act
    git_vmr()
        .current_dir(&clones)
        .arg("-C")
        .arg(&base)
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .success()
        .stderr(predicate::str::contains("Cloning into 'copy'"));

    // Assert
    assert!(base.join("copy/frontend/README.md").is_file());
    assert!(!clones.join("copy").exists());
}

#[test]
fn clone_keeps_a_root_repo_without_a_manifest_and_fails()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = tmp.path().join("project");
    init_repo(&source);
    commit_file(&source, "README.md");
    let clones = clone_dir(tmp.path());

    // Act
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg(&source)
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::ends_with(
            "fatal: cloned 'project', but it has no .gitvmr manifest\n\
             hint: the root repo's default branch may not have one\n"
        ));

    // Assert
    assert!(clones.join("project/README.md").is_file());
}

#[test]
fn clone_failed_git_process_exits_non_zero()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let clones = clone_dir(tmp.path());

    // Act
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg("foo")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr("fatal: repository 'foo' does not exist\n");

    // Assert
    assert!(!clones.join("foo").exists());
}

#[test]
fn clone_keeps_a_partial_vmr_that_clone_without_a_repository_completes()
{
    // Arrange: `api` is declared but has no source yet
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let remote = tmp.path().join("remote");
    fs::create_dir(&remote).expect("failed to create remote dir");
    child_sources(&remote, &["backend"]);
    let source =
        root_source(&remote, &[("api", "../api"), ("backend", "../backend")]);
    let clones = clone_dir(tmp.path());
    let copy = clones.join("copy");

    // Act + Assert: the failed child clone fails the command
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .failure()
        .stdout("Cloned (backend)\n")
        .stderr(
            predicate::str::is_match(r"\nfatal: .*api' does not .* \(api\)\n$")
                .expect("invalid regex")
        );
    assert!(copy.join("backend/README.md").is_file());
    assert!(!copy.join("api").exists());

    // Act + Assert: once `api` has a source, clone fills the gap
    child_sources(&remote, &["api"]);
    git_vmr()
        .current_dir(copy.join("backend"))
        .arg("clone")
        .assert()
        .success()
        .stdout("Cloned (api)\n")
        .stderr(predicate::str::is_empty());
    assert!(copy.join("api/README.md").is_file());
}

#[test]
fn clone_skips_a_child_repo_declared_without_a_url()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = root_source(tmp.path(), &[]);
    write_commit(
        &source,
        ".gitvmr",
        "[repo.scratch]\npath = \"scratch\"\n",
        "Declare scratch without a URL"
    );
    let clones = clone_dir(tmp.path());

    // Act + Assert
    git_vmr()
        .current_dir(&clones)
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .success()
        .stdout("no URL declared (scratch)\n");
    assert!(!clones.join("copy/scratch").exists());
}

#[test]
fn clone_without_a_repository_fails_outside_a_vmr()
{
    // Arrange
    let tmp = tempfile::tempdir().expect("failed to create temp dir");

    // Act + Assert
    git_vmr()
        .current_dir(tmp.path())
        .arg("clone")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::starts_with("fatal: not a virtual monorepo"));
}

#[test]
fn clone_never_passes_a_url_to_git_as_an_option()
{
    // Arrange: git would run this URL as the command serving the clone
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let remote = tmp.path().join("remote");
    fs::create_dir(&remote).expect("failed to create remote dir");
    let source = root_source(&remote, &[("x", "--upload-pack=touch ran;")]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .failure()
        .stderr(predicate::str::contains("url must not start with '-'"));

    // Assert
    assert!(!tmp.path().join("copy/ran").exists());
}

#[test]
fn clone_blocks_a_local_child_repo_url_that_git_does_not_allow()
{
    // Arrange: git's defaults, whatever the machine's own configuration
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = remote_vmr(tmp.path());
    let config = tmp.path().join("gitconfig");
    fs::write(&config, "").expect("failed to write config");
    let clone = |args: &[&str], dir: &Path| {
        let mut command = git_vmr();
        command
            .env_remove("GIT_ALLOW_PROTOCOL")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &config)
            .current_dir(dir)
            .arg("clone")
            .args(args);
        command
    };

    // Act + Assert: only the root repo is cloned
    let source = source.to_str().expect("path should be UTF-8");
    clone(&[source, "copy"], tmp.path()).assert().failure().stderr(
        predicate::str::contains(
            "hint: git blocks child repo URLs that are local paths; to allow \
             them, run 'git config --global protocol.file.allow always'"
        )
    );
    let copy = tmp.path().join("copy");
    assert!(copy.join(".gitvmr").exists());
    assert!(!copy.join("backend").exists());

    // Act + Assert: the setting it suggests works
    fs::write(&config, "[protocol \"file\"]\nallow = always\n")
        .expect("failed to write config");
    clone(&[], &copy).assert().success();
    assert!(copy.join("backend/README.md").exists());
}

#[test]
#[cfg(unix)]
fn clone_refuses_to_follow_a_symlink_out_of_the_vmr()
{
    // Arrange: the root repo tracks a symlink where `backend` goes
    let tmp = tempfile::tempdir().expect("failed to create temp dir");
    let source = remote_vmr(tmp.path());
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).expect("failed to create dir");
    std::os::unix::fs::symlink(&outside, source.join("backend"))
        .expect("failed to create symlink");
    git(&source, ["add", "--force", "backend"]);
    git(&source, ["commit", "--quiet", "-m", "Add symlink"]);

    // Act
    git_vmr()
        .current_dir(tmp.path())
        .arg("clone")
        .arg(&source)
        .arg("copy")
        .assert()
        .failure()
        .stdout("Cloned (frontend)\n")
        .stderr(predicate::str::contains(
            "refusing to clone through a symlink (backend)"
        ));

    // Assert
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

/// A VMR whose worktree root `wt` declares `api`, which its main root does
/// not, with a source to clone it from.
fn vmr_with_a_child_repo_only_its_worktree_root_declares() -> TestVmr
{
    // Make a worktree root
    let fixture = TestVmr::with_repos(&["backend"]);
    git_vmr()
        .current_dir(fixture.path())
        .args(["worktree", "add", "../wt"])
        .assert()
        .success();

    // Declare `api` there, by the URL of a new source
    let source = fixture.sibling("api-source");
    init_repo(&source);
    commit_file(&source, "README.md");
    let wt = fixture.sibling("wt");
    declare(&wt, &["api", "backend"]);
    let manifest =
        fs::read_to_string(wt.join(".gitvmr")).expect("failed to read");
    fs::write(
        wt.join(".gitvmr"),
        manifest
            .replace("file:///remotes/api.git", "SOURCE")
            .replace("\"SOURCE\"", &format!("'{}'", source.display()))
    )
    .expect("failed to write manifest");
    git(&wt, ["commit", "--quiet", "--all", "-m", "Declare api"]);

    fixture
}

#[test]
fn clone_in_a_worktree_root_adds_a_worktree_of_a_clone_in_the_main_root()
{
    // Arrange
    let fixture = vmr_with_a_child_repo_only_its_worktree_root_declares();
    let wt = fixture.sibling("wt");

    // Act
    git_vmr().current_dir(&wt).arg("clone").assert().success().stdout(
        predicate::str::contains("Cloned into '")
            .and(predicate::str::contains("new branch 'wt'"))
    );

    // Assert: both share a repo, and the worktree root can still be removed
    assert!(fixture.repo("api").join(".git").is_dir());
    assert!(wt.join("api/.git").is_file());
    assert_eq!(git_output(&wt.join("api"), ["branch", "--show-current"]), "wt");
    assert_eq!(
        git_output(&wt.join("api"), ["for-each-ref", "--format=%(upstream)"])
            .lines()
            .filter(|upstream| upstream.contains("master"))
            .count(),
        1,
        "only the default branch tracks the remote's"
    );
    git_vmr()
        .current_dir(fixture.path())
        .args(["worktree", "remove", "../wt"])
        .assert()
        .success();
    assert!(!wt.exists());
}

#[test]
fn clone_in_a_worktree_root_takes_the_default_branch_from_the_main_root()
{
    // Arrange: the worktree root is on the default branch, the main one is not
    let fixture = vmr_with_a_child_repo_only_its_worktree_root_declares();
    let wt = fixture.sibling("wt");
    git(fixture.path(), ["switch", "--quiet", "--create", "other"]);
    git(&wt, ["branch", "--quiet", "--force", "master", "wt"]);
    git(&wt, ["switch", "--quiet", "master"]);
    git(&fixture.repo("backend"), ["switch", "--quiet", "--create", "other"]);

    // Act
    git_vmr()
        .current_dir(&wt)
        .arg("clone")
        .assert()
        .success()
        .stdout(predicate::str::contains("Detached '"));

    // Assert
    let branch = |repo: &Path| git_output(repo, ["branch", "--show-current"]);
    assert_eq!(branch(&wt.join("api")), "master");
    assert_eq!(branch(&fixture.repo("api")), "");
}

#[test]
fn clone_in_a_worktree_root_uses_a_repo_the_main_root_has()
{
    // Arrange: the main root holds `api`, and its remote has branch `wt`
    let fixture = vmr_with_a_child_repo_only_its_worktree_root_declares();
    let source = fixture.sibling("api-source");
    git(&source, ["switch", "--quiet", "--create", "wt"]);
    write_commit(&source, "wt.md", "wt\n", "wt");
    git(fixture.path(), [
        "clone",
        "--quiet",
        source.to_str().expect("path should be UTF-8"),
        "api"
    ]);
    git(&fixture.repo("api"), ["switch", "--quiet", "--detach"]);
    git(&fixture.repo("api"), ["branch", "--quiet", "-D", "wt"]);
    let wt = fixture.sibling("wt");

    // Act
    git_vmr()
        .current_dir(&wt)
        .arg("clone")
        .assert()
        .success()
        .stdout(predicate::str::contains("Cloned").not());

    // Assert: it starts from the remote's branch
    assert!(wt.join("api/wt.md").exists());
    assert_eq!(
        git_output(&wt.join("api"), [
            "rev-parse",
            "--abbrev-ref",
            "wt@{upstream}"
        ]),
        "origin/wt"
    );
}

#[test]
fn clone_in_a_worktree_root_never_uses_another_child_repo_of_the_main_root()
{
    // Arrange: `api` is where the main root holds `backend`
    let fixture = TestVmr::with_repos(&["backend"]);
    git(fixture.path(), ["worktree", "add", "--quiet", "../wt"]);
    let wt = fixture.sibling("wt");
    fs::write(
        wt.join(".gitvmr"),
        "[repo.api]\npath = \"backend\"\nurl = \"/nowhere\"\n"
    )
    .expect("failed to write manifest");

    // Act + Assert
    git_vmr().current_dir(&wt).arg("clone").assert().failure().stderr(
        predicate::str::contains("holds child repo 'backend' (backend)")
    );
    assert!(!wt.join("backend").exists());
}
