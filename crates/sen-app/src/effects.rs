//! Building each version for the effects view, and comparing the effects of a change.
//!
//! Building runs code from the MR (`build.rs`, proc macros), so it starts only on request,
//! in a copy of the commit exported from git, never in the checkout, with an environment
//! that holds no credentials. Cargo runs offline unless the user asked to fetch once.
//!
//! The copy is removed after each build. Build output stays in sen's cache to make the
//! next build fast, and is pruned by age and total size.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use eyre::{Result, WrapErr as _, bail};
use jiro::{Analysis, Effect, Held, ItemEffects, Site};
use sen_core::{Change, Region};
use sen_repo::{Oid, Repo};
use serde::Serialize;

/// Build output kept for all repositories together, at most.
const TARGET_LIMIT: u64 = 8 << 30;
/// Build output of a repository not used for this long is removed.
const TARGET_MAX_AGE: Duration = Duration::from_secs(14 * 86_400);
/// Cached manifests older than this are removed.
const MANIFESTS_MAX_AGE: Duration = Duration::from_secs(30 * 86_400);
/// Leftover exports (from a crash) older than this are removed.
const TREES_MAX_AGE: Duration = Duration::from_secs(86_400);

/// Environment passed to the build: what cargo and rustup need, and nothing else, so no
/// token or credential reaches the MR's build scripts.
const KEEP_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "RUSTUP_HOME",
    "CARGO_HOME",
    "SDKROOT",
    "DEVELOPER_DIR",
];

/// One compiled target of one version.
pub struct Built {
    pub package: String,
    pub target: String,
    pub analysis: Analysis,
}

pub enum Outcome {
    Done(Vec<Built>),
    /// A dependency is not in the local cargo cache; fetching needs the network.
    NeedsNetwork(String),
}

/// Exports `commit`, builds the targets of the packages that hold `paths`, and analyses
/// them. `step` reports progress.
pub fn build(
    repo: &Repo,
    commit: &Oid,
    paths: &[PathBuf],
    cache: &Path,
    online: bool,
    step: &dyn Fn(String),
) -> Result<Outcome> {
    let trees = cache.join("trees");
    std::fs::create_dir_all(&trees)?;
    let dir = trees.join(format!("{}-{}", &commit[..commit.len().min(12)], std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _cleanup = RemoveOnDrop(dir.clone());
    step(format!("Exporting {} from git", &commit[..commit.len().min(10)]));
    repo.export(commit, &dir)?;
    // rustc records the path it is given; a canonical one matches the debug info.
    let dir = dir.canonicalize()?;

    let target_dir = cache.join("target").join(repo_key(repo));
    std::fs::create_dir_all(&target_dir)?;
    let _ = std::fs::write(target_dir.join(".sen-last-used"), b"");

    let mut packages: BTreeMap<PathBuf, Package> = BTreeMap::new();
    for p in paths {
        if let Some(pkg) = package_of(&dir, p)? {
            packages.entry(pkg.manifest.clone()).or_insert(pkg);
        }
    }
    if packages.is_empty() {
        bail!("no Cargo package holds the changed Rust files");
    }
    let mut out = Vec::new();
    for pkg in packages.values() {
        if online {
            step(format!("Fetching dependencies of {}", pkg.name));
            let o = cargo(&dir).arg("fetch").arg("--manifest-path").arg(&pkg.manifest).output()?;
            if !o.status.success() {
                bail!("cargo fetch failed:\n{}", tail(&o.stderr));
            }
        }
        for target in &pkg.targets {
            step(format!("Building {} ({}), optimised", pkg.name, target.describe()));
            let ll = target_dir.join(format!("sen-{}-{}.ll", std::process::id(), target.name));
            let mut cmd = cargo(&dir);
            cmd.args(["rustc", "--release", "--offline", "--message-format", "short", "--manifest-path"])
                .arg(&pkg.manifest)
                .args(["-p", &pkg.name])
                .args(target.selector())
                .arg("--target-dir")
                .arg(&target_dir)
                .arg("--")
                .arg(format!("--emit=llvm-ir={}", ll.display()))
                .args(["-C", "codegen-units=1", "-C", "debuginfo=line-tables-only"]);
            let o = cmd.output().wrap_err("running cargo")?;
            if !o.status.success() {
                let err = tail(&o.stderr);
                if needs_network(&err) {
                    return Ok(Outcome::NeedsNetwork(err));
                }
                bail!("building {} failed:\n{err}", pkg.name);
            }
            step(format!("Analysing {} ({})", pkg.name, target.describe()));
            let text = std::fs::read_to_string(&ll).wrap_err("reading the compiler output")?;
            let _ = std::fs::remove_file(&ll);
            out.push(Built {
                package: pkg.name.clone(),
                target: target.describe(),
                analysis: Analysis::new(&text, &dir),
            });
        }
    }
    Ok(Outcome::Done(out))
}

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Cargo in `dir`, with a minimal environment: no credentials, no automatic toolchain
/// downloads, offline by default.
fn cargo(dir: &Path) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir).env_clear().stdin(Stdio::null());
    for k in KEEP_ENV {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.env("RUSTUP_AUTO_INSTALL", "0").env("CARGO_TERM_COLOR", "never").env("CARGO_INCREMENTAL", "0");
    cmd
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(30)..].join("\n")
}

fn needs_network(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("offline")
        && (e.contains("failed to download")
            || e.contains("no matching package")
            || e.contains("attempting to make an http request")
            || e.contains("failed to get")
            || e.contains("failed to load source")
            || e.contains("not available offline"))
}

/// The build output folder of a repository: one per repository, shared by its versions.
fn repo_key(repo: &Repo) -> String {
    use sha2::Digest as _;
    let h = sha2::Sha256::digest(repo.root().to_string_lossy().as_bytes());
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

struct Package {
    name: String,
    manifest: PathBuf,
    targets: Vec<Target>,
}

#[derive(Clone)]
struct Target {
    kind: TargetKind,
    name: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Lib,
    Bin,
}

impl Target {
    fn selector(&self) -> Vec<String> {
        match self.kind {
            TargetKind::Lib => vec!["--lib".into()],
            TargetKind::Bin => vec!["--bin".into(), self.name.clone()],
        }
    }

    fn describe(&self) -> String {
        match self.kind {
            TargetKind::Lib => "library".into(),
            TargetKind::Bin => format!("binary {}", self.name),
        }
    }
}

/// The package that holds `path`: the nearest `Cargo.toml` above it that names a package.
/// Its library and binaries; tests, benches and examples are left out.
fn package_of(root: &Path, path: &Path) -> Result<Option<Package>> {
    let mut dir = root.join(path);
    while dir.pop() && dir.starts_with(root) {
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        // Reads manifests only; runs no build script.
        let o = cargo(root)
            .args(["metadata", "--offline", "--no-deps", "--format-version", "1", "--manifest-path"])
            .arg(&manifest)
            .output()?;
        if !o.status.success() {
            bail!("cargo metadata failed:\n{}", tail(&o.stderr));
        }
        let meta: serde_json::Value = serde_json::from_slice(&o.stdout)?;
        let manifest = manifest.canonicalize()?;
        let Some(pkg) = meta["packages"].as_array().into_iter().flatten().find(|p| {
            p["manifest_path"].as_str().map(PathBuf::from).and_then(|m| m.canonicalize().ok()).as_ref()
                == Some(&manifest)
        }) else {
            // A workspace manifest without a package: keep looking up? No: the file is
            // not in a package.
            return Ok(None);
        };
        let mut targets = Vec::new();
        for t in pkg["targets"].as_array().into_iter().flatten() {
            let kinds: Vec<&str> = t["kind"].as_array().into_iter().flatten().filter_map(|k| k.as_str()).collect();
            let name = t["name"].as_str().unwrap_or("").to_owned();
            if kinds.iter().any(|k| matches!(*k, "lib" | "rlib" | "dylib" | "cdylib" | "staticlib")) {
                targets.push(Target { kind: TargetKind::Lib, name });
            } else if kinds.contains(&"bin") {
                targets.push(Target { kind: TargetKind::Bin, name });
            }
        }
        return Ok(Some(Package { name: pkg["name"].as_str().unwrap_or("").to_owned(), manifest, targets }));
    }
    Ok(None)
}

/// Removes old and excess cache contents. Safe to run while sen is idle; skips anything
/// in use by this process.
pub fn prune(cache: &Path) {
    let now = SystemTime::now();
    let age = |p: &Path| {
        p.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).unwrap_or_default()
    };
    let mine = format!("-{}", std::process::id());
    for e in std::fs::read_dir(cache.join("trees")).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(&mine) && age(&e.path()) > TREES_MAX_AGE {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    for e in std::fs::read_dir(cache.join("manifests")).into_iter().flatten().flatten() {
        if age(&e.path()) > MANIFESTS_MAX_AGE {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    // Build output: by last use, then by total size, oldest first.
    let mut targets: Vec<(PathBuf, Duration, u64)> = std::fs::read_dir(cache.join("target"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let p = e.path();
            let used = age(&p.join(".sen-last-used"));
            let size = dir_size(&p);
            (p, used, size)
        })
        .collect();
    targets.sort_by_key(|(_, used, _)| std::cmp::Reverse(*used));
    let mut total: u64 = targets.iter().map(|(_, _, s)| s).sum();
    for (p, used, size) in targets {
        if used > TARGET_MAX_AGE || total > TARGET_LIMIT {
            let _ = std::fs::remove_dir_all(&p);
            total = total.saturating_sub(size);
        }
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

// Comparing one change's effects before and after.

/// What sen says about one effect of a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub effect: Effect,
    /// There on both sides, only after, or only before.
    pub status: Status,
    pub before: Vec<Site>,
    pub after: Vec<Site>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Kept,
    New,
    Gone,
}

/// One lock the item takes, and what changed in what happens while it is held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldRow {
    pub lock: String,
    pub status: Status,
    pub before: Option<Held>,
    pub after: Option<Held>,
    /// Effects under the lock only after, and only before.
    pub added: Vec<Effect>,
    pub removed: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeEffects {
    /// Whether each side's code of this item was compiled; `None` for a side the change
    /// does not have.
    pub compiled: [Option<bool>; 2],
    pub rows: Vec<Row>,
    pub held: Vec<HeldRow>,
}

/// The effects of a change's item on one side, over every built target.
fn side(built: &[Built], regions: &[Region]) -> Option<ItemEffects> {
    let r = regions.first()?;
    let path = r.path.to_string_lossy();
    let mut all = ItemEffects::default();
    for b in built {
        let e = b.analysis.item(&path, r.item.start as u32, r.item.end as u32);
        if e.compiled {
            all.compiled = true;
            for s in e.sites {
                if !all.sites.contains(&s) {
                    all.sites.push(s);
                }
            }
            for h in e.held {
                if !all.held.contains(&h) {
                    all.held.push(h);
                }
            }
        }
    }
    Some(all)
}

pub fn compare(change: &Change, base: &[Built], head: &[Built]) -> ChangeEffects {
    let before = side(base, &change.before);
    let after = side(head, &change.after);
    let mut rows: BTreeMap<Effect, Row> = BTreeMap::new();
    for (k, s) in [(0, &before), (1, &after)] {
        // A poisoned lock is part of taking the lock: shown with it, not on its own.
        for site in s
            .iter()
            .flat_map(|s| &s.sites)
            .filter(|s| !matches!(s.effect, Effect::Panic { cause: jiro::PanicCause::Poisoned }))
        {
            let row = rows.entry(site.effect.clone()).or_insert_with(|| Row {
                effect: site.effect.clone(),
                status: Status::Kept,
                before: vec![],
                after: vec![],
            });
            if k == 0 { row.before.push(site.clone()) } else { row.after.push(site.clone()) }
        }
    }
    let both = before.is_some() && after.is_some();
    for row in rows.values_mut() {
        row.status = match (row.before.is_empty(), row.after.is_empty()) {
            (false, true) if both => Status::Gone,
            (true, false) if both => Status::New,
            _ => Status::Kept,
        };
    }

    let label = |h: &Held| jiro::held::lock_label(&h.lock).unwrap_or_default();
    let mut held: BTreeMap<(String, u32), HeldRow> = BTreeMap::new();
    // Locks are matched by label, in order of appearance.
    let mut count: BTreeMap<(usize, String), u32> = BTreeMap::new();
    for (k, s) in [(0, &before), (1, &after)] {
        for h in s.iter().flat_map(|s| &s.held) {
            let l = label(h);
            let n = count.entry((k, l.clone())).or_default();
            let key = (l.clone(), *n);
            *n += 1;
            let row = held.entry(key).or_insert_with(|| HeldRow {
                lock: l,
                status: Status::Kept,
                before: None,
                after: None,
                added: vec![],
                removed: vec![],
            });
            if k == 0 { row.before = Some(h.clone()) } else { row.after = Some(h.clone()) }
        }
    }
    for row in held.values_mut() {
        let effects = |h: &Option<Held>| -> Vec<Effect> {
            let mut v: Vec<Effect> = h.iter().flat_map(|h| h.under.iter().map(|s| s.effect.clone())).collect();
            v.sort();
            v.dedup();
            v
        };
        let (b, a) = (effects(&row.before), effects(&row.after));
        row.added = a.iter().filter(|e| !b.contains(e)).cloned().collect();
        row.removed = b.iter().filter(|e| !a.contains(e)).cloned().collect();
        row.status = match (&row.before, &row.after) {
            (Some(_), None) if both => Status::Gone,
            (None, Some(_)) if both => Status::New,
            _ => Status::Kept,
        };
    }
    ChangeEffects {
        compiled: [before.as_ref().map(|s| s.compiled), after.as_ref().map(|s| s.compiled)],
        rows: rows.into_values().collect(),
        held: held.into_values().collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use jiro::Order;

    fn git(dir: &Path, args: &[&str]) {
        let s = Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap();
        assert!(s.success());
    }

    const BEFORE: &str = "use std::sync::Mutex;\n\npub struct S {\n    a: Mutex<u32>,\n    b: Mutex<Vec<u8>>,\n}\n\n#[inline(never)]\npub fn work(s: &S, x: u8) {\n    let n = *s.a.lock().unwrap();\n    s.b.lock().unwrap().push(x.wrapping_add(n as u8));\n}\n";
    const AFTER: &str = "use std::sync::Mutex;\n\npub struct S {\n    a: Mutex<u32>,\n    b: Mutex<Vec<u8>>,\n}\n\n#[inline(never)]\npub fn work(s: &S, x: u8) {\n    let mut b = s.b.lock().unwrap();\n    let n = *s.a.lock().unwrap();\n    b.push(x.wrapping_add(n as u8));\n    std::thread::sleep(std::time::Duration::from_millis(1));\n}\n\n#[inline(never)]\npub fn other(s: &S) -> u32 {\n    let _a = s.a.lock().unwrap();\n    let b = s.b.lock().unwrap();\n    b.len() as u32\n}\n";

    #[test]
    fn builds_both_versions_and_compares_a_change() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("repo");
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(
            d.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(d.join("src/lib.rs"), BEFORE).unwrap();
        git(&d, &["init", "-q"]);
        git(&d, &["add", "."]);
        git(&d, &["commit", "-qm", "one"]);
        std::fs::write(d.join("src/lib.rs"), AFTER).unwrap();
        git(&d, &["commit", "-qam", "two"]);

        let repo = Repo::open(&d).unwrap();
        let cache = tmp.path().join("cache");
        let paths = [PathBuf::from("src/lib.rs")];
        let side = |rev: &str| {
            let commit = repo.resolve(rev).unwrap();
            match build(&repo, &commit, &paths, &cache, false, &|_| {}).unwrap() {
                Outcome::Done(b) => b,
                Outcome::NeedsNetwork(m) => panic!("{m}"),
            }
        };
        let (base, head) = (side("HEAD~1"), side("HEAD"));
        assert_eq!(base.len(), 1);
        assert!(std::fs::read_dir(cache.join("trees")).unwrap().next().is_none(), "the export is removed");

        let region = |start, end| Region {
            path: PathBuf::from("src/lib.rs"),
            item: sen_core::Lines { start, end },
            changed: vec![],
        };
        let change: Change = serde_json::from_value(serde_json::json!({
            "before": [], "after": [], "verdict": {"kind": "Unexplained", "claimed": null}, "hints": []
        }))
        .map(|mut c: Change| {
            c.before = vec![region(9, 12)];
            c.after = vec![region(9, 14)];
            c
        })
        .unwrap_or_else(|e| panic!("{e}"));
        let e = compare(&change, &base, &head);
        assert_eq!(e.compiled, [Some(true), Some(true)]);
        let new: Vec<&Effect> = e.rows.iter().filter(|r| r.status == Status::New).map(|r| &r.effect).collect();
        assert!(new.iter().any(|e| matches!(e, Effect::Syscall { what } if what == "sleep")), "{new:?}");
        let b = e.held.iter().find(|h| h.lock == "Mutex<alloc::vec::Vec<u8>>").expect("b is held");
        assert!(b.added.iter().any(|e| matches!(e, Effect::Lock { .. })), "a is now taken under b: {b:?}");

        let order: Vec<Order> = head.iter().flat_map(|b| b.analysis.order()).collect();
        assert_eq!(jiro::held::conflicts(&order).len(), 1, "{order:#?}");
        assert!(order.iter().all(|o| o.file.as_deref() == Some("src/lib.rs")));
    }
}
