//! A call graph over functions as debug info sees them: a function compiled on its own and
//! a function inlined into another are the same node, so "what this function does" covers
//! both. Effects are summed up from the leaves, so a node knows everything it can reach.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use serde::Serialize;

use crate::ir::{Callee, Function, Module};
use crate::known::{self, Class, Effect, PanicCause};

pub struct Graph {
    pub(crate) nodes: Vec<Node>,
    by_key: HashMap<String, usize>,
    /// Everything each node can reach, itself included.
    reach: Vec<BTreeSet<Effect>>,
}

pub(crate) struct Node {
    /// Demangled, without hashes.
    pub name: String,
    pub file: Option<String>,
    /// Where it is declared.
    pub line: u32,
    pub class: Class,
    /// Effects of its own instructions, with the line in this node.
    pub direct: Vec<(Effect, u32)>,
    /// Calls and inlined calls out of it, with the line in this node.
    pub edges: BTreeSet<(usize, u32)>,
}

/// One effect a function can have, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Site {
    pub effect: Effect,
    /// The line in the function's own source file where it starts: the call, or the
    /// operation itself.
    pub line: u32,
    /// The calls in between, outermost first, ending at the function that has the effect.
    pub via: Vec<String>,
}

impl Graph {
    pub fn build(m: &Module) -> Graph {
        let mut g = Graph { nodes: Vec::new(), by_key: HashMap::new(), reach: Vec::new() };
        let defined: HashMap<&str, &Function> = m.functions.iter().map(|f| (f.symbol.as_str(), f)).collect();
        for f in &m.functions {
            let own = g.function_node(m, f);
            let normal = normal_blocks(f);
            for b in f.blocks.iter().filter(|b| normal.contains(b.label.as_str())) {
                for inst in &b.insts {
                    let frames = inst.dbg.map(|d| m.frames(d)).unwrap_or_default();
                    // Inlined calls: each frame calls the one inside it.
                    let mut ids: Vec<usize> = frames.iter().map(|fr| g.subprogram_node(m, fr.subprogram)).collect();
                    if ids.is_empty() {
                        ids.push(own);
                    }
                    for k in 1..frames.len() {
                        let (outer, inner) = (ids[k], ids[k - 1]);
                        if outer != inner {
                            g.nodes[outer].edges.insert((inner, frames[k].line));
                        }
                    }
                    let owner = ids[0];
                    let line = frames.first().map_or(0, |f| f.line);
                    let Some(callee) = &inst.callee else { continue };
                    match callee {
                        Callee::Direct(sym) => {
                            if let Some(target) = defined.get(sym.as_str()) {
                                let t = g.function_node(m, target);
                                if t != owner {
                                    g.nodes[owner].edges.insert((t, line));
                                }
                            } else {
                                let name = known::demangle(sym);
                                if let Class::Effects(es) = known::class_of_external(&name) {
                                    let poisoned = frames.iter().any(|fr| {
                                        m.subprogram(fr.subprogram)
                                            .and_then(|s| s.linkage)
                                            .is_some_and(|l| known::demangle(&l).contains("PoisonError"))
                                    });
                                    for e in es {
                                        let e = match e {
                                            Effect::Panic { cause: PanicCause::Unwrap } if poisoned => {
                                                Effect::Panic { cause: PanicCause::Poisoned }
                                            }
                                            e => e,
                                        };
                                        g.nodes[owner].direct.push((e, line));
                                    }
                                }
                            }
                        }
                        Callee::Indirect if known::known_indirect(&g.nodes[owner].name) => {}
                        Callee::Indirect => g.nodes[owner].direct.push((
                            Effect::Unknown { why: "calls through a pointer (dyn, fn pointer or closure)".into() },
                            line,
                        )),
                        Callee::Asm(body) => {
                            let b = body.to_ascii_lowercase();
                            if b.contains("svc") || b.contains("syscall") {
                                g.nodes[owner].direct.push((Effect::Syscall { what: "inline assembly".into() }, line));
                            } else if !b.trim().is_empty() {
                                g.nodes[owner].direct.push((Effect::Unknown { why: "inline assembly".into() }, line));
                            }
                        }
                    }
                }
            }
        }
        g.summarise();
        g
    }

    fn add(&mut self, key: String, name: String, file: Option<String>, line: u32) -> usize {
        if let Some(&i) = self.by_key.get(&key) {
            return i;
        }
        let class = known::class_of_function(&name);
        let direct = match &class {
            Class::Effects(es) => es.iter().map(|e| (e.clone(), line)).collect(),
            _ => Vec::new(),
        };
        self.nodes.push(Node { name, file, line, class, direct, edges: BTreeSet::new() });
        self.by_key.insert(key, self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    /// The key a subprogram's node is stored under.
    fn key_of(m: &Module, sp: u32) -> String {
        match m.subprogram(sp) {
            Some(s) => s
                .linkage
                .clone()
                .unwrap_or_else(|| format!("{}@{}:{}", s.name, s.file.as_deref().unwrap_or(""), s.line)),
            None => format!("!{sp}"),
        }
    }

    /// The node of a subprogram, if the graph has one.
    pub(crate) fn find_subprogram(&self, m: &Module, sp: u32) -> Option<usize> {
        self.by_key.get(&Self::key_of(m, sp)).copied()
    }

    /// The node of a compiled function.
    pub(crate) fn find_function(&self, m: &Module, f: &Function) -> Option<usize> {
        match f.subprogram {
            Some(sp) if m.subprogram(sp).is_some() => self.find_subprogram(m, sp),
            _ => self.by_key.get(&f.symbol).copied(),
        }
    }

    pub(crate) fn find_symbol(&self, m: &Module, symbol: &str) -> Option<usize> {
        let f = m.functions.iter().find(|f| f.symbol == symbol)?;
        self.find_function(m, f)
    }

    fn subprogram_node(&mut self, m: &Module, sp: u32) -> usize {
        let Some(s) = m.subprogram(sp) else { return self.add(format!("!{sp}"), format!("!{sp}"), None, 0) };
        let name = s.linkage.as_deref().map(known::demangle).unwrap_or_else(|| s.name.clone());
        self.add(Self::key_of(m, sp), name, s.file, s.line)
    }

    fn function_node(&mut self, m: &Module, f: &Function) -> usize {
        match f.subprogram {
            Some(sp) if m.subprogram(sp).is_some() => self.subprogram_node(m, sp),
            _ => self.add(f.symbol.clone(), known::demangle(&f.symbol), None, 0),
        }
    }

    /// Sums each node's reach from its callees, one strongly connected component at a time.
    fn summarise(&mut self) {
        let n = self.nodes.len();
        let succ: Vec<Vec<usize>> = self
            .nodes
            .iter()
            .map(|node| match node.class {
                // An effect or a clean function: what it does inside does not count.
                Class::Effects(_) | Class::Clean => Vec::new(),
                Class::Follow => node.edges.iter().map(|(t, _)| *t).collect(),
            })
            .collect();
        let comps = tarjan(&succ);
        let mut comp_of = vec![0; n];
        for (c, members) in comps.iter().enumerate() {
            for &v in members {
                comp_of[v] = c;
            }
        }
        // Tarjan yields components callees first.
        let mut reach_c: Vec<BTreeSet<Effect>> = vec![BTreeSet::new(); comps.len()];
        for (c, members) in comps.iter().enumerate() {
            let mut set = BTreeSet::new();
            for &v in members {
                set.extend(self.nodes[v].direct.iter().map(|(e, _)| e.clone()));
                for &w in &succ[v] {
                    if comp_of[w] != c {
                        set.extend(reach_c[comp_of[w]].iter().cloned());
                    }
                }
            }
            reach_c[c] = set;
        }
        self.reach = (0..n).map(|v| reach_c[comp_of[v]].clone()).collect();
    }

    /// Nodes for functions written in `file` (absolute) between `start` and `end`: the
    /// function itself, its closures and any function nested in it.
    pub fn nodes_in(&self, file: &str, start: u32, end: u32) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&i| {
                let n = &self.nodes[i];
                n.file.as_deref() == Some(file) && (start..=end).contains(&n.line)
            })
            .collect()
    }

    /// Everything the given functions can do, by line. Effects of the functions'
    /// own closures and nested functions count as their own.
    pub fn sites(&self, starts: &[usize]) -> Vec<Site> {
        let own: HashSet<usize> = starts.iter().copied().collect();
        let mut out: BTreeMap<(Effect, u32), Vec<String>> = BTreeMap::new();
        let mut put = |e: &Effect, line: u32, via: Vec<String>| {
            let slot = out.entry((e.clone(), line)).or_insert_with(|| via.clone());
            if via.len() < slot.len() {
                *slot = via;
            }
        };
        for &s in starts {
            let node = &self.nodes[s];
            if let Class::Effects(es) = &node.class {
                for e in es {
                    put(e, node.line, Vec::new());
                }
                continue;
            }
            for (e, line) in &node.direct {
                put(e, *line, Vec::new());
            }
            for &(t, line) in &node.edges {
                if own.contains(&t) {
                    continue;
                }
                for e in &self.reach[t] {
                    put(e, line, self.path(t, e));
                }
            }
        }
        out.into_iter().map(|((effect, line), via)| Site { effect, line, via }).collect()
    }

    /// The shortest chain of calls from `from` to a node with `effect`, by name.
    fn path(&self, from: usize, effect: &Effect) -> Vec<String> {
        let mut prev: HashMap<usize, usize> = HashMap::new();
        let mut queue = VecDeque::from([from]);
        let mut seen = HashSet::from([from]);
        while let Some(v) = queue.pop_front() {
            let node = &self.nodes[v];
            if node.direct.iter().any(|(e, _)| e == effect) {
                let mut chain = vec![v];
                let mut cur = v;
                while let Some(&p) = prev.get(&cur) {
                    chain.push(p);
                    cur = p;
                }
                chain.reverse();
                return chain.into_iter().map(|i| self.nodes[i].name.clone()).collect();
            }
            if !matches!(node.class, Class::Follow) {
                continue;
            }
            for &(t, _) in &node.edges {
                if self.reach[t].contains(effect) && seen.insert(t) {
                    prev.insert(t, v);
                    queue.push_back(t);
                }
            }
        }
        vec![self.nodes[from].name.clone()]
    }

    pub(crate) fn reach(&self, v: usize) -> &BTreeSet<Effect> {
        &self.reach[v]
    }
}

/// Blocks that run without unwinding: reachable from the entry along normal edges, and
/// not landing pads.
pub(crate) fn normal_blocks(f: &Function) -> HashSet<&str> {
    let by_label: HashMap<&str, &crate::ir::Block> = f.blocks.iter().map(|b| (b.label.as_str(), b)).collect();
    let mut seen = HashSet::new();
    let Some(entry) = f.blocks.first() else { return seen };
    let mut stack = vec![entry.label.as_str()];
    while let Some(l) = stack.pop() {
        let Some(b) = by_label.get(l) else { continue };
        if b.landing || !seen.insert(l) {
            continue;
        }
        stack.extend(b.next.iter().map(String::as_str));
    }
    seen
}

/// Strongly connected components, callees before callers. Iterative, for deep graphs.
fn tarjan(succ: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = succ.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0; n], vec![false; n]);
    let (mut stack, mut comps, mut next) = (Vec::new(), Vec::new(), 0);
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        while let Some(&mut (v, ref mut i)) = work.last_mut() {
            if *i == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on[v] = true;
            }
            if let Some(&w) = succ[v].get(*i) {
                *i += 1;
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut comp = Vec::new();
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                comps.push(comp);
            }
        }
    }
    comps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tarjan_orders_callees_first() {
        // 0 -> 1 -> 2 -> 1, 0 -> 3
        let comps = tarjan(&[vec![1, 3], vec![2], vec![1], vec![]]);
        let pos = |v: usize| comps.iter().position(|c| c.contains(&v)).unwrap();
        assert_eq!(pos(1), pos(2));
        assert!(pos(1) < pos(0) && pos(3) < pos(0));
    }
}
