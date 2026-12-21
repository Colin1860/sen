//! jiro on real compiler output: the fixture crate is built here, for this machine.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use jiro::graph::{Graph, Site};
use jiro::held::{self, Held};
use jiro::ir::Module;
use jiro::known::Effect;

struct Built {
    graph: Graph,
    held: std::collections::HashMap<usize, Vec<Held>>,
    file: String,
    source: String,
}

fn built() -> &'static Built {
    static B: OnceLock<Built> = OnceLock::new();
    B.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture");
        let out = std::env::temp_dir().join(format!("jiro-fixture-{}", std::process::id()));
        let ll = out.join("fx.ll");
        let mut cmd = Command::new(env!("CARGO"));
        cmd.args(["rustc", "--quiet", "--release", "--lib", "--offline", "--manifest-path"])
            .arg(dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(out.join("target"));
        // Another target's output, to check it on this machine: only IR is made, no linking.
        if let Ok(t) = std::env::var("JIRO_FIXTURE_TARGET") {
            cmd.args(["--target", &t]);
        }
        let status = cmd
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", ll.display()))
            .args(["-C", "codegen-units=1", "-C", "debuginfo=line-tables-only"])
            .status()
            .expect("cargo runs");
        assert!(status.success());
        let text = std::fs::read_to_string(&ll).unwrap();
        let _ = std::fs::remove_dir_all(&out);
        let file = dir.join("src/lib.rs").to_string_lossy().into_owned();
        let source = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        let module = Module::parse(&text);
        let graph = Graph::build(&module);
        let held = held::held(&module, &graph);
        Built { graph, held, file, source }
    })
}

/// The graph nodes of the function named `name` in the fixture.
fn nodes(name: &str) -> Vec<usize> {
    let b = built();
    let lines: Vec<&str> = b.source.lines().collect();
    let start = lines.iter().position(|l| l.contains(&format!("fn {name}("))).expect("function in fixture") + 1;
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("end of function");
    b.graph.nodes_in(&b.file, start as u32, end as u32 + 1)
}

/// The effects of the function named `name` in the fixture.
fn sites(name: &str) -> Vec<Site> {
    built().graph.sites(&nodes(name))
}

fn held_in(name: &str) -> Vec<Held> {
    nodes(name).iter().flat_map(|n| built().held.get(n).cloned().unwrap_or_default()).collect()
}

fn kinds(sites: &[Site]) -> Vec<String> {
    let mut out: Vec<String> = sites
        .iter()
        .map(|s| match &s.effect {
            Effect::Lock { primitive, of, blocking } => {
                format!("lock {primitive}<{}>{}", of.as_deref().unwrap_or("?"), if *blocking { "" } else { " try" })
            }
            Effect::Wait { what } => format!("wait {what}"),
            Effect::Syscall { what } => format!("syscall {what}"),
            Effect::Panic { cause } => format!("panic {cause:?}"),
            Effect::Alloc { .. } => "alloc".into(),
            Effect::Unknown { .. } => "unknown".into(),
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn plain_function_does_nothing() {
    assert_eq!(kinds(&sites("plain")), Vec::<String>::new());
}

#[test]
fn locks_with_their_type() {
    assert_eq!(kinds(&sites("takes_a")), ["lock Mutex<u32>", "panic Poisoned"]);
    assert!(kinds(&sites("tries")).contains(&"lock Mutex<u32> try".to_owned()));
    assert!(
        kinds(&sites("reads")).contains(&"lock RwLock read<alloc::string::String>".to_owned()),
        "{:?}",
        kinds(&sites("reads"))
    );
}

#[test]
fn through_a_callee_with_the_path() {
    let s = sites("via_callee");
    assert!(kinds(&s).contains(&"lock Mutex<u32>".to_owned()));
    let lock = s.iter().find(|s| matches!(s.effect, Effect::Lock { .. })).unwrap();
    assert!(lock.via.first().is_some_and(|v| v.ends_with("takes_a")), "{:?}", lock.via);
}

#[test]
fn allocations_are_followed_into_std_generics() {
    assert!(kinds(&sites("alloc_under_lock")).contains(&"alloc".to_owned()), "{:?}", kinds(&sites("alloc_under_lock")));
    assert!(kinds(&sites("map_insert")).contains(&"alloc".to_owned()), "{:?}", kinds(&sites("map_insert")));
}

#[test]
fn panics_by_cause() {
    assert_eq!(kinds(&sites("index")), ["panic Bounds"]);
    assert_eq!(kinds(&sites("masked_index")), Vec::<String>::new(), "the optimiser removed the bounds check");
}

#[test]
fn system_calls_and_unknowns() {
    assert_eq!(kinds(&sites("sleeps")), ["syscall sleep"]);
    assert!(kinds(&sites("reads_file")).contains(&"syscall file I/O".to_owned()));
    assert_eq!(kinds(&sites("dynamic")), ["unknown"]);
    let env = kinds(&sites("env"));
    assert!(env.contains(&"alloc".to_owned()) && env.iter().any(|k| k.starts_with("lock std environment")), "{env:?}");
}

#[test]
fn effects_point_at_the_line() {
    let s = sites("dropped_early");
    let sleep = s.iter().find(|s| matches!(&s.effect, Effect::Syscall { .. })).unwrap();
    let line = built().source.lines().nth(sleep.line as usize - 1).unwrap();
    assert!(line.contains("sleeps()"), "{line}");
}

#[test]
fn allocation_while_holding_a_lock() {
    let h = held_in("alloc_under_lock");
    assert_eq!(h.len(), 1, "{h:#?}");
    assert!(h[0].released);
    assert!(kinds(&h[0].under).contains(&"alloc".to_owned()), "{:?}", kinds(&h[0].under));
}

#[test]
fn nothing_under_a_lock_released_early() {
    let h = held_in("dropped_early");
    assert_eq!(h.len(), 1, "{h:#?}");
    assert!(h[0].released);
    assert!(!kinds(&h[0].under).iter().any(|k| k.starts_with("syscall")), "{:?}", kinds(&h[0].under));
    let line = |n: u32| built().source.lines().nth(n as usize - 1).unwrap().to_owned();
    assert!(line(h[0].line).contains("lock()"), "{}", line(h[0].line));
    assert!(
        h[0].until.iter().any(|&u| line(u).contains("drop(g)")),
        "{:?}",
        h[0].until.iter().map(|&u| line(u)).collect::<Vec<_>>()
    );
}

#[test]
fn lock_order_both_ways_is_a_conflict() {
    let h = held_in("a_then_b");
    let outer = h.iter().find(|h| held::lock_label(&h.lock).as_deref() == Some("Mutex<u32>")).expect("a is taken");
    assert!(kinds(&outer.under).contains(&"lock Mutex<alloc::vec::Vec<u8>>".to_owned()), "{:?}", kinds(&outer.under));
    let order = held::order(&built().graph, &built().held);
    let conflicts = held::conflicts(&order);
    assert_eq!(conflicts.len(), 1, "{order:#?}");
    let (a, b) = &conflicts[0];
    assert!(a.function.ends_with("b_then_a") || a.function.ends_with("a_then_b"), "{a:?}");
    assert_ne!(a.function, b.function);
}
