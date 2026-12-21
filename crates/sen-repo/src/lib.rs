//! Reads diffs and file contents at given commits from a local git repository, using the
//! `git` command. Read-only: never checks out, never touches the working tree or index.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use eyre::{OptionExt as _, Result, WrapErr as _, bail, ensure};

/// A full object id, as git prints it.
pub type Oid = String;

pub struct Repo {
    root: PathBuf,
}

/// One entry of `git diff --raw` between two commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawChange {
    pub status: Status,
    pub old: Option<Entry>,
    pub new: Option<Entry>,
}

/// A file on one side of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub mode: u32,
    pub oid: Oid,
}

impl Entry {
    /// A gitlink (submodule commit), which has no blob to read.
    pub fn is_submodule(&self) -> bool {
        self.mode == 0o160000
    }
}

/// Result of [`Repo::grep_at`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grep {
    pub hits: Vec<GrepHit>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrepHit {
    pub path: PathBuf,
    /// 1-based.
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Added,
    Deleted,
    Modified,
    /// With git's similarity score, 0-100.
    Renamed(u8),
    TypeChanged,
}

impl Repo {
    /// Opens the repository containing `dir`.
    pub fn open(dir: &Path) -> Result<Self> {
        let out = git_in(dir, &["rev-parse", "--show-toplevel"])?;
        Ok(Repo { root: PathBuf::from(String::from_utf8(out)?.trim_end()) })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves a revision to a full commit id.
    pub fn resolve(&self, rev: &str) -> Result<Oid> {
        ensure!(!rev.starts_with('-'), "revision may not start with '-': {rev}");
        let spec = format!("{rev}^{{commit}}");
        let out = self
            .git(&["rev-parse", "--verify", "--end-of-options", &spec])
            .wrap_err_with(|| format!("unknown revision {rev}"))?;
        Ok(String::from_utf8(out)?.trim_end().to_owned())
    }

    pub fn merge_base(&self, a: &Oid, b: &Oid) -> Result<Oid> {
        let out = self.git(&["merge-base", "--end-of-options", a, b])?;
        Ok(String::from_utf8(out)?.trim_end().to_owned())
    }

    /// Files that differ between two commits, with rename detection.
    pub fn changed_files(&self, base: &Oid, head: &Oid) -> Result<Vec<RawChange>> {
        let out = self.git(&[
            "diff",
            "--raw",
            "-z",
            "--no-abbrev",
            "-M",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            base,
            head,
        ])?;
        parse_raw(&out)
    }

    /// Reads many blobs with one `git cat-file --batch`. Results are in the order of `oids`.
    pub fn blobs(&self, oids: &[Oid]) -> Result<Vec<Vec<u8>>> {
        let mut blobs = Vec::with_capacity(oids.len());
        self.each_blob(oids, |_, b| {
            blobs.push(b);
            Ok(())
        })?;
        Ok(blobs)
    }

    /// Writes the regular files of a commit below `dir`, which must not exist yet.
    /// Symlinks and submodules are left out, so nothing can be written outside `dir`.
    pub fn export(&self, commit: &Oid, dir: &Path) -> Result<()> {
        ensure!(!dir.exists(), "{} already exists", dir.display());
        std::fs::create_dir_all(dir)?;
        let out = self.git(&["ls-tree", "-r", "-z", "--full-tree", "--end-of-options", commit])?;
        let mut files: Vec<(PathBuf, Oid, bool)> = Vec::new();
        for entry in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let Some(tab) = entry.iter().position(|&b| b == b'\t') else { continue };
            let meta = String::from_utf8_lossy(&entry[..tab]);
            let parts: Vec<&str> = meta.split(' ').collect();
            let path = path_from_bytes(&entry[tab + 1..]);
            // Git never stores `..` or absolute paths, but the check is cheap.
            if !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                continue;
            }
            if let [mode, "blob", oid] = parts.as_slice()
                && (*mode == "100644" || *mode == "100755")
            {
                files.push((path, (*oid).to_owned(), *mode == "100755"));
            }
        }
        let oids: Vec<Oid> = files.iter().map(|(_, o, _)| o.clone()).collect();
        self.each_blob(&oids, |i, bytes| {
            let (path, _, exec) = &files[i];
            let to = dir.join(path);
            std::fs::create_dir_all(to.parent().expect("inside dir"))?;
            std::fs::write(&to, bytes)?;
            #[cfg(unix)]
            if *exec {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))?;
            }
            Ok(())
        })
    }

    /// Streams blobs through one `git cat-file --batch`, in the order of `oids`.
    fn each_blob(&self, oids: &[Oid], mut f: impl FnMut(usize, Vec<u8>) -> Result<()>) -> Result<()> {
        if oids.is_empty() {
            return Ok(());
        }
        let mut child = self
            .command(&["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .wrap_err("running git cat-file")?;
        let mut stdin = child.stdin.take().expect("piped");
        let input: String = oids.iter().map(|o| format!("{o}\n")).collect();
        // Write from a thread: git starts answering before it has read everything.
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
        let mut stdout = BufReader::new(child.stdout.take().expect("piped"));
        for (i, oid) in oids.iter().enumerate() {
            let mut header = String::new();
            stdout.read_line(&mut header)?;
            let parts: Vec<&str> = header.trim_end().split(' ').collect();
            match parts.as_slice() {
                [got, "blob", size] if got == oid => {
                    let size: usize = size.parse()?;
                    let mut buf = vec![0; size + 1]; // content and a trailing newline
                    stdout.read_exact(&mut buf)?;
                    buf.pop();
                    f(i, buf)?;
                }
                _ => bail!("git cat-file: unexpected answer for {oid}: {}", header.trim_end()),
            }
        }
        writer.join().expect("writer thread")?;
        let status = child.wait()?;
        ensure!(status.success(), "git cat-file failed: {status}");
        Ok(())
    }

    /// A file's content at a commit. `None` if the path does not exist there or is not a file.
    pub fn file_at(&self, commit: &Oid, path: &Path) -> Result<Option<Vec<u8>>> {
        let path = path.to_str().ok_or_eyre("path is not UTF-8")?;
        let spec = format!("{commit}:{path}");
        let kind = self.command(&["cat-file", "-t", "--end-of-options", &spec]).output().wrap_err("running git")?;
        if !kind.status.success() || kind.stdout.trim_ascii() != b"blob" {
            return Ok(None);
        }
        Ok(Some(self.git(&["cat-file", "blob", "--end-of-options", &spec])?))
    }

    /// All file paths at a commit, sorted.
    pub fn files_at(&self, commit: &Oid) -> Result<Vec<PathBuf>> {
        let out = self.git(&["ls-tree", "-r", "-z", "--name-only", "--end-of-options", commit])?;
        let mut paths: Vec<PathBuf> = out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(path_from_bytes).collect();
        paths.sort();
        Ok(paths)
    }

    /// Regular files at a commit with their blob ids, sorted by path. Submodules and
    /// symlinks are left out.
    pub fn blobs_at(&self, commit: &Oid) -> Result<Vec<(PathBuf, Oid)>> {
        let out = self.git(&["ls-tree", "-r", "-z", "--full-tree", "--end-of-options", commit])?;
        let mut files = Vec::new();
        for entry in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            // <mode> SP <type> SP <oid> TAB <path>
            let Some(tab) = entry.iter().position(|&b| b == b'\t') else { continue };
            let meta = String::from_utf8_lossy(&entry[..tab]);
            let parts: Vec<&str> = meta.split(' ').collect();
            if let [mode, "blob", oid] = parts.as_slice()
                && mode.starts_with("100")
            {
                files.push((path_from_bytes(&entry[tab + 1..]), (*oid).to_owned()));
            }
        }
        files.sort();
        Ok(files)
    }

    /// Commits reachable from `rev` that changed `path`, newest first, committed at or after
    /// `since` (Unix seconds): id and commit time. Merges are left out, so each change is
    /// counted once, where it was made. At most `limit`.
    pub fn history(&self, rev: &str, path: &Path, since: i64, limit: usize) -> Result<Vec<(Oid, i64)>> {
        let path = path.to_str().ok_or_eyre("path is not UTF-8")?;
        let out = self.git(&[
            "log",
            "--no-merges",
            "--format=%H %ct",
            // Git reads `@0` as no date at all and then matches nothing.
            &format!("--since=@{}", since.max(1)),
            &format!("--max-count={limit}"),
            "--end-of-options",
            rev,
            "--",
            path,
        ])?;
        let text = String::from_utf8_lossy(&out);
        Ok(text
            .lines()
            .filter_map(|l| {
                let (oid, time) = l.split_once(' ')?;
                Some((oid.to_owned(), time.parse().ok()?))
            })
            .collect())
    }

    /// Lines containing `needle` (fixed string, case-insensitive) in text files at a commit.
    /// At most `limit` hits; `truncated` tells whether there were more.
    pub fn grep_at(&self, commit: &Oid, needle: &str, limit: usize) -> Result<Grep> {
        let out = self
            .command(&["grep", "-n", "-z", "-I", "-F", "-i", "--no-color", "-e", needle, commit])
            .output()
            .wrap_err("running git grep")?;
        // Exit code 1 means no match.
        if !out.status.success() && out.status.code() != Some(1) {
            bail!("git grep: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let mut hits = Vec::new();
        let mut truncated = false;
        let prefix = format!("{commit}:");
        for line in out.stdout.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
            if hits.len() == limit {
                truncated = true;
                break;
            }
            // <commit>:<path>\0<line>\0<text>
            let mut parts = line.splitn(3, |&b| b == 0);
            let (Some(path), Some(n), Some(text)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let path = path.strip_prefix(prefix.as_bytes()).unwrap_or(path);
            let Some(n) = std::str::from_utf8(n).ok().and_then(|n| n.parse().ok()) else { continue };
            hits.push(GrepHit {
                path: path_from_bytes(path),
                line: n,
                text: String::from_utf8_lossy(text).into_owned(),
            });
        }
        Ok(Grep { hits, truncated })
    }

    /// The commit the checkout is at; `None` before the first commit.
    pub fn checkout_head(&self) -> Result<Option<Oid>> {
        let out =
            self.command(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).output().wrap_err("running git")?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8(out.stdout)?.trim_end().to_owned()))
    }

    /// The branch the checkout is on; `None` when HEAD is detached.
    pub fn current_branch(&self) -> Result<Option<String>> {
        let out = self.command(&["symbolic-ref", "--quiet", "--short", "HEAD"]).output().wrap_err("running git")?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(String::from_utf8(out.stdout)?.trim_end().to_owned()))
    }

    /// How many commits `head` has that `base` does not, merges included.
    pub fn commits_between(&self, base: &Oid, head: &Oid) -> Result<usize> {
        let range = format!("{base}..{head}");
        let out = self.git(&["rev-list", "--count", "--end-of-options", &range])?;
        Ok(String::from_utf8(out)?.trim().parse()?)
    }

    /// Tracked files whose content in the checkout (staged or not) differs from HEAD.
    /// Only reads: with GIT_OPTIONAL_LOCKS=0 git does not refresh the index.
    pub fn uncommitted(&self) -> Result<Vec<PathBuf>> {
        if self.checkout_head()?.is_none() {
            return Ok(Vec::new());
        }
        let out = self.git(&[
            "diff",
            "--name-only",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules",
            "--end-of-options",
            "HEAD",
        ])?;
        Ok(out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(path_from_bytes).collect())
    }

    /// `(name, fetch URL)` of every remote.
    pub fn remotes(&self) -> Result<Vec<(String, String)>> {
        let out =
            self.command(&["config", "-z", "--get-regexp", r"^remote\..*\.url$"]).output().wrap_err("running git")?;
        // Exit code 1: no remotes.
        if !out.status.success() {
            return Ok(Vec::new());
        }
        Ok(out
            .stdout
            .split(|&b| b == 0)
            .filter_map(|e| {
                let e = std::str::from_utf8(e).ok()?;
                let (key, url) = e.split_once('\n')?;
                let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
                Some((name.to_owned(), url.to_owned()))
            })
            .collect())
    }

    /// Whether the repository has this commit.
    pub fn has_commit(&self, oid: &str) -> bool {
        !oid.starts_with('-')
            && self
                .command(&["cat-file", "-e", &format!("{oid}^{{commit}}")])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    }

    /// Downloads the objects for `refs` from `remote` without creating or moving any ref and
    /// without writing FETCH_HEAD. The working tree and index are not touched.
    pub fn fetch_objects(&self, remote: &str, refs: &[&str]) -> Result<()> {
        ensure!(!remote.starts_with('-'), "remote may not start with '-': {remote}");
        ensure!(refs.iter().all(|r| !r.starts_with('-') && !r.contains(':')), "unexpected ref to fetch");
        let mut args = vec![
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            "--no-auto-gc",
            "--no-auto-maintenance",
            "--end-of-options",
            remote,
        ];
        args.extend_from_slice(refs);
        self.git(&args).map(drop)
    }

    fn command(&self, args: &[&str]) -> Command {
        command_in(&self.root, args)
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>> {
        git_in(&self.root, args)
    }
}

/// A git command with settings that keep it read-only and its output stable.
fn command_in(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(["-c", "core.quotepath=off", "-c", "core.fsmonitor=false", "--no-pager"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_EXTERNAL_DIFF");
    cmd
}

fn git_in(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = command_in(dir, args).output().wrap_err("running git")?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Parses `git diff --raw -z --no-abbrev`:
/// `:<old mode> <new mode> <old oid> <new oid> <status>\0<path>\0[<new path>\0]`.
fn parse_raw(out: &[u8]) -> Result<Vec<RawChange>> {
    let mut fields = out.split(|&b| b == 0).filter(|f| !f.is_empty());
    let mut changes = Vec::new();
    while let Some(meta) = fields.next() {
        let meta = std::str::from_utf8(meta)?;
        let meta = meta.strip_prefix(':').ok_or_eyre("raw diff: missing ':'")?;
        let [old_mode, new_mode, old_oid, new_oid, status] = meta.split(' ').collect::<Vec<_>>()[..] else {
            bail!("raw diff: bad line {meta}");
        };
        let mut path = || -> Result<PathBuf> {
            let f = fields.next().ok_or_eyre("raw diff: missing path")?;
            Ok(path_from_bytes(f))
        };
        let first = path()?;
        let old_mode = u32::from_str_radix(old_mode, 8)?;
        let new_mode = u32::from_str_radix(new_mode, 8)?;
        let entry = |path: PathBuf, mode, oid: &str| Entry { path, mode, oid: oid.to_owned() };
        let change = match status.as_bytes().first() {
            Some(b'A') => RawChange { status: Status::Added, old: None, new: Some(entry(first, new_mode, new_oid)) },
            Some(b'D') => RawChange { status: Status::Deleted, old: Some(entry(first, old_mode, old_oid)), new: None },
            Some(b'M' | b'T') => RawChange {
                status: if status.starts_with('M') { Status::Modified } else { Status::TypeChanged },
                old: Some(entry(first.clone(), old_mode, old_oid)),
                new: Some(entry(first, new_mode, new_oid)),
            },
            Some(b'R') => {
                let second = path()?;
                RawChange {
                    status: Status::Renamed(status[1..].parse().unwrap_or(0)),
                    old: Some(entry(first, old_mode, old_oid)),
                    new: Some(entry(second, new_mode, new_oid)),
                }
            }
            _ => bail!("raw diff: unsupported status {status}"),
        };
        changes.push(change);
    }
    Ok(changes)
}

#[cfg(unix)]
fn path_from_bytes(b: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(b))
}

#[cfg(not(unix))]
fn path_from_bytes(b: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modify_rename_add() {
        let z = "0".repeat(40);
        let a = "a".repeat(40);
        let raw = format!(
            ":100644 100644 {z} {a} M\0src/lib.rs\0:100644 100644 {a} {a} R097\0old.rs\0new dir/new.rs\0:000000 100644 {z} {a} A\0x\0"
        );
        let c = parse_raw(raw.as_bytes()).unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].status, Status::Modified);
        assert_eq!(c[1].status, Status::Renamed(97));
        assert_eq!(c[1].new.as_ref().unwrap().path, PathBuf::from("new dir/new.rs"));
        assert_eq!(c[2].old, None);
    }
}
