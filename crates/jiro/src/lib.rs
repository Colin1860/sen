//! Effects of Rust code, from optimised LLVM IR with line tables: which locks, waits,
//! system calls, panics and allocations a function can reach, what happens while it holds
//! a lock, and in which order locks are taken.
//!
//! Every answer is "may happen", "none found", or "cannot tell". A call that cannot be
//! followed (precompiled code, a pointer) is reported as such, never as "none".

pub mod graph;
pub mod held;
pub mod ir;
pub mod known;

use std::collections::HashMap;

use serde::Serialize;

pub use graph::Site;
pub use held::{Held, Order};
pub use known::{Effect, PanicCause};

/// One compiled crate target.
pub struct Analysis {
    graph: graph::Graph,
    held: HashMap<usize, Vec<Held>>,
    /// The folder the crate was built in; source paths are relative to it.
    root: String,
}

/// What one source item (a function, with its closures) can do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ItemEffects {
    /// False when no code of the item was compiled: a generic nobody instantiates, code
    /// under `#[cfg(test)]` or another `cfg`, or not a function.
    pub compiled: bool,
    pub sites: Vec<Site>,
    pub held: Vec<Held>,
}

impl Analysis {
    pub fn new(ll: &str, root: &std::path::Path) -> Analysis {
        let module = ir::Module::parse(ll);
        let graph = graph::Graph::build(&module);
        let held = held::held(&module, &graph);
        Analysis { graph, held, root: root.to_string_lossy().trim_end_matches('/').to_owned() }
    }

    /// The item written in `path` (relative to the root) on lines `start..=end`.
    pub fn item(&self, path: &str, start: u32, end: u32) -> ItemEffects {
        let file = format!("{}/{}", self.root, path);
        let nodes = self.graph.nodes_in(&file, start, end);
        if nodes.is_empty() {
            return ItemEffects::default();
        }
        let held = nodes.iter().flat_map(|n| self.held.get(n).cloned().unwrap_or_default()).collect();
        ItemEffects { compiled: true, sites: self.graph.sites(&nodes), held }
    }

    /// Every "takes B while holding A", with the file relative to the root.
    pub fn order(&self) -> Vec<Order> {
        let prefix = format!("{}/", self.root);
        held::order(&self.graph, &self.held)
            .into_iter()
            .map(|mut o| {
                o.file = o.file.and_then(|f| f.strip_prefix(&prefix).map(str::to_owned));
                o
            })
            .collect()
    }
}
