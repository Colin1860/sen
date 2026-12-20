//! Runs against a real git repository built in a temporary directory.

use std::path::Path;
use std::process::Command;

use sen_repo::{Repo, Status};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn changes_and_blobs_between_two_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q"]);
    std::fs::write(d.join("keep.rs"), "fn a() {}\n").unwrap();
    std::fs::write(d.join("old.rs"), "1\n2\n3\n4\n5\n6\n7\n8\n").unwrap();
    std::fs::write(d.join("gone.rs"), "x\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "base"]);
    let base_ref = git(d, &["rev-parse", "HEAD"]);

    std::fs::write(d.join("keep.rs"), "fn a() { b() }\n").unwrap();
    git(d, &["mv", "old.rs", "new.rs"]);
    git(d, &["rm", "-q", "gone.rs"]);
    std::fs::write(d.join("added.rs"), "y\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "head"]);

    let repo = Repo::open(d).unwrap();
    let base = repo.resolve(&base_ref).unwrap();
    let head = repo.resolve("HEAD").unwrap();
    let mut changes = repo.changed_files(&base, &head).unwrap();
    changes.sort_by_key(|c| c.new.as_ref().or(c.old.as_ref()).unwrap().path.clone());

    let statuses: Vec<_> = changes.iter().map(|c| c.status).collect();
    assert_eq!(statuses, [Status::Added, Status::Deleted, Status::Modified, Status::Renamed(100)]);

    let keep = &changes[2];
    let blobs = repo
        .blobs(&[keep.old.as_ref().unwrap().oid.clone(), keep.new.as_ref().unwrap().oid.clone()])
        .unwrap();
    assert_eq!(blobs, [b"fn a() {}\n".to_vec(), b"fn a() { b() }\n".to_vec()]);
}

#[test]
fn rejects_option_like_revisions() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q"]);
    let repo = Repo::open(tmp.path()).unwrap();
    assert!(repo.resolve("--output=/tmp/x").is_err());
}
