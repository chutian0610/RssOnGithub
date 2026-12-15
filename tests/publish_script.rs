use std::process::{Command, Output};

use tempfile::{TempDir, tempdir};

fn run_git(directory: &TempDir, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("--git-dir")
        .arg(directory.path().join("remote.git"))
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("git output is UTF-8")
}

fn run_publisher(directory: &TempDir, message: &str, body: &str) -> Output {
    let source = directory.path().join("source");
    let cname = directory.path().join("CNAME");
    std::fs::write(
        source.join("index.html"),
        format!("<!doctype html><main>{body}</main>"),
    )
    .unwrap();
    Command::new(env!("CARGO_MANIFEST_DIR").to_owned() + "/scripts/publish-gh-pages.sh")
        .args([
            "--source-dir",
            source.to_str().unwrap(),
            "--remote-url",
            directory.path().join("remote.git").to_str().unwrap(),
            "--branch",
            "gh-pages",
            "--commit-message",
            message,
            "--cname-file",
            cname.to_str().unwrap(),
        ])
        .output()
        .expect("run publishing script")
}

#[test]
fn publishes_orphan_site_branch_and_replaces_the_previous_deployment() {
    let temp = tempdir().expect("create temporary directory");
    let source = temp.path().join("source");
    let cname = temp.path().join("CNAME");
    std::fs::create_dir_all(source.join("assets")).unwrap();
    std::fs::write(
        source.join("index.html"),
        "<!doctype html><main>first</main>",
    )
    .unwrap();
    std::fs::write(source.join("assets/site.css"), "body{margin:0}").unwrap();
    std::fs::write(&cname, "github.victorchu.info\n").unwrap();
    Command::new("git")
        .args([
            "init",
            "--bare",
            "--initial-branch=gh-pages",
            temp.path().join("remote.git").to_str().unwrap(),
        ])
        .output()
        .expect("create bare repository");

    let first = run_publisher(&temp, "first publish", "first");
    assert!(
        first.status.success(),
        "first publish failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_commit = run_git(&temp, &["rev-parse", "refs/heads/gh-pages"]);
    assert_eq!(
        run_git(&temp, &["rev-list", "--count", "refs/heads/gh-pages"]),
        "1\n"
    );
    assert_eq!(
        run_git(&temp, &["show", "-s", "--format=%P", "refs/heads/gh-pages"]),
        "\n"
    );
    let files = run_git(
        &temp,
        &["ls-tree", "-r", "--name-only", "refs/heads/gh-pages"],
    );
    for expected in [".nojekyll", "CNAME", "assets/site.css", "index.html"] {
        assert!(files.contains(expected), "missing {expected} in:\n{files}");
    }

    let second = run_publisher(&temp, "second publish", "second");
    assert!(
        second.status.success(),
        "second publish failed: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let second_commit = run_git(&temp, &["rev-parse", "refs/heads/gh-pages"]);
    assert_ne!(first_commit, second_commit);
    assert_eq!(
        run_git(&temp, &["show", "-s", "--format=%P", "refs/heads/gh-pages"]),
        "\n"
    );
    let files = run_git(
        &temp,
        &["ls-tree", "-r", "--name-only", "refs/heads/gh-pages"],
    );
    assert!(files.contains("index.html"));
}
