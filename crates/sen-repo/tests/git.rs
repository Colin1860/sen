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

#[test]
fn files_and_search_at_a_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q"]);
    std::fs::create_dir(d.join("src")).unwrap();
    std::fs::write(d.join("src/a.rs"), "fn alpha() {}\nfn Beta() {}\n").unwrap();
    std::fs::write(d.join("b.bin"), b"x\0alpha").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "one"]);
    let repo = Repo::open(d).unwrap();
    let head = repo.resolve("HEAD").unwrap();

    assert_eq!(repo.files_at(&head).unwrap(), [std::path::PathBuf::from("b.bin"), "src/a.rs".into()]);
    assert_eq!(repo.file_at(&head, "src/a.rs".as_ref()).unwrap().unwrap(), b"fn alpha() {}\nfn Beta() {}\n");
    assert_eq!(repo.file_at(&head, "src".as_ref()).unwrap(), None, "a directory is not a file");
    assert_eq!(repo.file_at(&head, "nope".as_ref()).unwrap(), None);

    let g = repo.grep_at(&head, "beta", 10).unwrap();
    assert_eq!(g.hits.len(), 1, "binary files are skipped, case is ignored");
    assert_eq!((g.hits[0].path.to_str().unwrap(), g.hits[0].line), ("src/a.rs", 2));
    assert!(repo.grep_at(&head, "fn", 1).unwrap().truncated);
    assert!(repo.grep_at(&head, "zzz", 10).unwrap().hits.is_empty());
}

#[test]
fn checkout_head_and_uncommitted_files() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q"]);
    let repo = Repo::open(d).unwrap();
    assert_eq!(repo.checkout_head().unwrap(), None);
    assert!(repo.uncommitted().unwrap().is_empty());

    std::fs::write(d.join("a.rs"), "1\n").unwrap();
    std::fs::write(d.join("b.rs"), "1\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "one"]);
    let head = git(d, &["rev-parse", "HEAD"]);
    assert_eq!(repo.checkout_head().unwrap().as_deref(), Some(head.as_str()));
    assert!(repo.uncommitted().unwrap().is_empty());

    std::fs::write(d.join("a.rs"), "2\n").unwrap();
    std::fs::write(d.join("untracked.rs"), "x\n").unwrap();
    std::fs::write(d.join("b.rs"), "2\n").unwrap();
    git(d, &["add", "b.rs"]);
    let mut dirty = repo.uncommitted().unwrap();
    dirty.sort();
    assert_eq!(dirty, [Path::new("a.rs"), Path::new("b.rs")]);
}

#[test]
fn fetches_objects_without_writing_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let (up, d) = (tmp.path().join("upstream"), tmp.path().join("clone"));
    std::fs::create_dir(&up).unwrap();
    git(&up, &["init", "-q", "-b", "main"]);
    std::fs::write(up.join("a.rs"), "1\n").unwrap();
    git(&up, &["add", "."]);
    git(&up, &["commit", "-qm", "one"]);
    git(tmp.path(), &["clone", "-q", up.to_str().unwrap(), d.to_str().unwrap()]);

    // A merge request head that exists only under refs/merge-requests upstream.
    std::fs::write(up.join("a.rs"), "2\n").unwrap();
    git(&up, &["commit", "-qam", "two"]);
    let mr_head = git(&up, &["rev-parse", "HEAD"]);
    git(&up, &["update-ref", "refs/merge-requests/1/head", &mr_head]);
    git(&up, &["reset", "-q", "--hard", "HEAD~1"]);

    let repo = Repo::open(&d).unwrap();
    assert_eq!(repo.remotes().unwrap(), [("origin".to_owned(), up.to_str().unwrap().to_owned())]);
    assert!(!repo.has_commit(&mr_head));
    let refs_before = git(&d, &["for-each-ref"]);
    let head_before = git(&d, &["rev-parse", "HEAD"]);

    repo.fetch_objects("origin", &["refs/merge-requests/1/head"]).unwrap();

    assert!(repo.has_commit(&mr_head));
    assert_eq!(git(&d, &["for-each-ref"]), refs_before);
    assert_eq!(git(&d, &["rev-parse", "HEAD"]), head_before);
    assert!(!d.join(".git/FETCH_HEAD").exists());
    assert!(repo.fetch_objects("--upload-pack=x", &["main"]).is_err());
    assert!(repo.fetch_objects("origin", &["main:refs/heads/evil"]).is_err());
}

#[test]
fn blobs_at_and_history_of_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q"]);
    std::fs::create_dir(d.join("src")).unwrap();
    std::fs::write(d.join("src/a.rs"), "1\n").unwrap();
    std::fs::write(d.join("b.txt"), "b\n").unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "one"]);
    std::fs::write(d.join("src/a.rs"), "2\n").unwrap();
    git(d, &["commit", "-qam", "two"]);
    std::fs::write(d.join("b.txt"), "c\n").unwrap();
    git(d, &["commit", "-qam", "three"]);
    #[cfg(unix)]
    std::os::unix::fs::symlink("b.txt", d.join("link")).unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "four"]);

    let repo = Repo::open(d).unwrap();
    let head = repo.resolve("HEAD").unwrap();
    let files = repo.blobs_at(&head).unwrap();
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.to_str().unwrap()).collect();
    assert_eq!(paths, ["b.txt", "src/a.rs"], "symlinks are left out");
    assert_eq!(repo.blobs(&[files[1].1.clone()]).unwrap(), [b"2\n".to_vec()]);

    let hist = repo.history("HEAD", Path::new("src/a.rs"), 0, 10).unwrap();
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0].0, repo.resolve("HEAD~2").unwrap(), "newest first");
    let tomorrow = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 86_400;
    assert!(repo.history("HEAD", Path::new("src/a.rs"), tomorrow, 10).unwrap().is_empty());
    assert_eq!(repo.history("HEAD", Path::new("src/a.rs"), 0, 1).unwrap().len(), 1);
}

#[test]
fn export_writes_files_and_modes_but_no_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("repo");
    std::fs::create_dir_all(d.join("src")).unwrap();
    git(&d, &["init", "-q"]);
    std::fs::write(d.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(d.join("run.sh"), "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(d.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("/etc", d.join("etc")).unwrap();
    }
    git(&d, &["add", "."]);
    git(&d, &["commit", "-qm", "one"]);
    std::fs::write(d.join("src/a.rs"), "changed in the checkout\n").unwrap();

    let repo = Repo::open(&d).unwrap();
    let out = tmp.path().join("export");
    repo.export(&repo.resolve("HEAD").unwrap(), &out).unwrap();
    assert_eq!(std::fs::read_to_string(out.join("src/a.rs")).unwrap(), "fn a() {}\n", "the commit, not the checkout");
    assert!(!out.join("etc").exists(), "symlinks are left out");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(out.join("run.sh")).unwrap().permissions().mode() & 0o111, 0o111);
    }
    assert!(repo.export(&repo.resolve("HEAD").unwrap(), &out).is_err(), "never into an existing folder");
}
