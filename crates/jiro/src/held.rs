//! What happens while a lock is held, and which locks are taken while holding another.
//!
//! Within one compiled function: from the instruction that takes a lock, follow the
//! control flow (not unwinding) until the guard of that lock type is dropped. Whatever can
//! happen on the way happens under the lock. A guard that is returned or stored leaves the
//! function still held: then "held past the end of the function".
//!
//! Locks are told apart by the type they protect. Two `Mutex<u32>` look alike, so a
//! release can be matched to the wrong one; the result says "same type" where that matters.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::graph::{Graph, Site, normal_blocks};
use crate::ir::{Callee, Frame, Function, Module};
use crate::known::{self, Class, Effect, PanicCause};

/// One place a lock is taken, and what happens until it is released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Held {
    pub lock: Effect,
    /// Where it is taken, in the function's file.
    pub line: u32,
    /// False when a guard can leave the function still held.
    pub released: bool,
    /// Where it is released, on the paths that release it: the critical section runs
    /// from `line` to the last of these.
    pub until: Vec<u32>,
    /// What can happen while it is held.
    pub under: Vec<Site>,
}

/// "Takes `second` while holding `first`", somewhere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Order {
    pub first: String,
    pub second: String,
    /// The function, and the line where the second lock is taken (or the call leading to it).
    pub function: String,
    pub file: Option<String>,
    pub line: u32,
}

/// A lock's name for order and matching: "Mutex<u32>".
pub fn lock_label(e: &Effect) -> Option<String> {
    match e {
        Effect::Lock { primitive, of, .. } => Some(match of {
            Some(t) => format!("{primitive}<{t}>"),
            None => primitive.clone(),
        }),
        _ => None,
    }
}

/// The type a guard drop releases, from its name: `T` in `MutexGuard<T>`.
fn released_type(name: &str) -> Option<String> {
    if !(name.contains("drop") || name.contains("unlock")) {
        return None;
    }
    let i = name.find("Guard<")?;
    let before = &name[..i];
    let kind_start = before.rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |k| k + 1);
    let kind = &name[kind_start..i];
    if !matches!(
        kind,
        "Mutex" | "RwLockRead" | "RwLockWrite" | "ReentrantMutex" | "MappedMutex" | "RwLockUpgradableRead"
    ) {
        return None;
    }
    let args_start = i + "Guard<".len();
    let mut depth = 1;
    let mut end = args_start;
    for (k, c) in name[args_start..].char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    end = args_start + k;
                    break;
                }
            }
            _ => {}
        }
    }
    let args = &name[args_start..end];
    // lock_api guards carry the raw lock first: `MutexGuard<RawMutex, T>`.
    let t = if name[..i].contains("lock_api::") { args.split_once(", ").map_or(args, |(_, t)| t) } else { args };
    Some(t.trim().to_owned())
}

/// The protected type of a lock effect.
fn lock_type(e: &Effect) -> Option<&str> {
    match e {
        Effect::Lock { of, .. } => of.as_deref(),
        _ => None,
    }
}

struct Ctx<'a> {
    m: &'a Module,
    g: &'a Graph,
}

/// What one instruction does, as seen from the compiled function.
#[derive(Default)]
struct InstFacts {
    /// A lock taken here: the effect and the inlined copy that takes it (for grouping).
    takes: Option<(Effect, u32)>,
    /// The protected type of a guard dropped here.
    releases: Option<String>,
    effects: Vec<(Effect, Vec<String>)>,
    /// Line in the compiled function.
    line: u32,
}

impl Ctx<'_> {
    fn node_name(&self, sp: u32) -> Option<(usize, &str)> {
        let n = self.g.find_subprogram(self.m, sp)?;
        Some((n, self.g.nodes[n].name.as_str()))
    }

    fn facts(&self, frames: &[Frame], callee: Option<&Callee>) -> InstFacts {
        let mut f = InstFacts { line: frames.last().map_or(0, |fr| fr.line), ..Default::default() };
        // Outermost first, without the compiled function itself. Each inlined copy is
        // known by its call site: the location of the frame just outside it.
        let n = frames.len();
        for j in (0..n.saturating_sub(1)).rev() {
            let fr = &frames[j];
            let call_site = frames[j + 1].location;
            let Some((node, name)) = self.node_name(fr.subprogram) else { continue };
            if let Some(t) = released_type(name) {
                f.releases = Some(t);
                return f;
            }
            match &self.g.nodes[node].class {
                Class::Effects(es) => {
                    for e in es {
                        if matches!(e, Effect::Lock { .. }) && f.takes.is_none() {
                            f.takes = Some((e.clone(), call_site));
                        } else {
                            f.effects.push((e.clone(), vec![name.to_owned()]));
                        }
                    }
                    return f;
                }
                Class::Clean => return f,
                Class::Follow => {}
            }
        }
        let poisoned =
            frames.iter().any(|fr| self.node_name(fr.subprogram).is_some_and(|(_, n)| n.contains("PoisonError")));
        match callee {
            Some(Callee::Direct(sym)) => {
                if let Some(t) = self.g.find_symbol(self.m, sym) {
                    let name = self.g.nodes[t].name.clone();
                    if let Some(ty) = released_type(&name) {
                        f.releases = Some(ty);
                        return f;
                    }
                    if let Class::Effects(es) = &self.g.nodes[t].class
                        && let Some(lock) = es.iter().find(|e| matches!(e, Effect::Lock { .. }))
                    {
                        f.takes = Some((lock.clone(), u32::MAX));
                    }
                    for e in self.g.reach(t) {
                        if f.takes.as_ref().is_some_and(|(l, _)| l == e) {
                            continue;
                        }
                        f.effects.push((e.clone(), vec![name.clone()]));
                    }
                } else {
                    let name = known::demangle(sym);
                    if let Some(ty) = released_type(&name) {
                        f.releases = Some(ty);
                        return f;
                    }
                    if let Class::Effects(es) = known::class_of_external(&name) {
                        for e in es {
                            let e = match e {
                                Effect::Panic { cause: PanicCause::Unwrap } if poisoned => {
                                    Effect::Panic { cause: PanicCause::Poisoned }
                                }
                                e => e,
                            };
                            f.effects.push((e, vec![name.clone()]));
                        }
                    }
                }
            }
            Some(Callee::Indirect)
                if frames
                    .first()
                    .and_then(|fr| self.node_name(fr.subprogram))
                    .is_some_and(|(_, n)| known::known_indirect(n)) => {}
            Some(Callee::Indirect) => f.effects.push((
                Effect::Unknown { why: "calls through a pointer (dyn, fn pointer or closure)".into() },
                Vec::new(),
            )),
            Some(Callee::Asm(_)) => f.effects.push((Effect::Unknown { why: "inline assembly".into() }, Vec::new())),
            None => {}
        }
        f
    }

    /// Held regions of one compiled function.
    fn function(&self, func: &Function) -> Vec<Held> {
        let normal = normal_blocks(func);
        let index: HashMap<&str, usize> = func.blocks.iter().enumerate().map(|(i, b)| (b.label.as_str(), i)).collect();
        let facts: Vec<Vec<InstFacts>> = func
            .blocks
            .iter()
            .map(|b| {
                b.insts
                    .iter()
                    .map(|inst| {
                        let frames = inst.dbg.map(|d| self.m.frames(d)).unwrap_or_default();
                        self.facts(&frames, inst.callee.as_ref())
                    })
                    .collect()
            })
            .collect();

        // Each lock taken: the first instruction of each inlined copy, in block order.
        let mut starts: Vec<(usize, usize, Effect, u32)> = Vec::new();
        let mut seen_copies: HashSet<u32> = HashSet::new();
        for (bi, b) in func.blocks.iter().enumerate() {
            if !normal.contains(b.label.as_str()) {
                continue;
            }
            for (ii, f) in facts[bi].iter().enumerate() {
                if let Some((lock, copy)) = &f.takes
                    && (*copy == u32::MAX || seen_copies.insert(*copy))
                {
                    starts.push((bi, ii, lock.clone(), *copy));
                }
            }
        }

        let mut out = Vec::new();
        for (bi, ii, lock, copy) in starts {
            let ty = lock_type(&lock).map(str::to_owned);
            let mut under: BTreeMap<(Effect, u32), Vec<String>> = BTreeMap::new();
            let mut released = true;
            let mut until = BTreeSet::new();
            // Walk forward from just after the acquisition.
            let mut visited: HashSet<usize> = HashSet::new();
            let mut stack: Vec<(usize, usize)> = vec![(bi, ii + 1)];
            while let Some((b, from)) = stack.pop() {
                let block = &func.blocks[b];
                let mut stopped = false;
                for (k, f) in facts[b].iter().enumerate().skip(from) {
                    if f.releases.is_some() && (ty.is_none() || f.releases == ty) {
                        until.insert(f.line);
                        stopped = true;
                        break;
                    }
                    // The rest of the same acquisition (its poison check) is part of taking it.
                    let same = f.takes.as_ref().is_some_and(|(_, c)| *c == copy && copy != u32::MAX);
                    if same || (b == bi && k == ii) {
                        continue;
                    }
                    if let Some((other, _)) = &f.takes {
                        under.entry((other.clone(), f.line)).or_default();
                    }
                    for (e, via) in &f.effects {
                        if matches!(e, Effect::Panic { cause: PanicCause::Poisoned }) {
                            continue;
                        }
                        let slot = under.entry((e.clone(), f.line)).or_insert_with(|| via.clone());
                        if via.len() < slot.len() {
                            *slot = via.clone();
                        }
                    }
                }
                if stopped {
                    continue;
                }
                if block.returns {
                    released = false;
                }
                for next in &block.next {
                    if let Some(&n) = index.get(next.as_str())
                        && normal.contains(next.as_str())
                        && visited.insert(n)
                    {
                        stack.push((n, 0));
                    }
                }
            }
            let line = facts[bi][ii].line;
            out.push(Held {
                lock,
                line,
                released,
                until: until.into_iter().filter(|l| *l != 0).collect(),
                under: under.into_iter().map(|((effect, line), via)| Site { effect, line, via }).collect(),
            });
        }
        out
    }
}

/// Held regions per compiled function, by the function's graph node.
pub fn held(m: &Module, g: &Graph) -> HashMap<usize, Vec<Held>> {
    let ctx = Ctx { m, g };
    let mut out: HashMap<usize, Vec<Held>> = HashMap::new();
    for f in &m.functions {
        let Some(node) = g.find_function(m, f) else { continue };
        if !matches!(g.nodes[node].class, Class::Follow) {
            continue;
        }
        let regions = ctx.function(f);
        if !regions.is_empty() {
            out.entry(node).or_default().extend(regions);
        }
    }
    out
}

/// Every "takes B while holding A" pair, from held regions.
pub fn order(g: &Graph, held: &HashMap<usize, Vec<Held>>) -> Vec<Order> {
    let mut out = BTreeSet::new();
    for (&node, regions) in held {
        for h in regions {
            let Some(first) = lock_label(&h.lock) else { continue };
            for s in &h.under {
                if let Some(second) = lock_label(&s.effect) {
                    out.insert(Order {
                        first: first.clone(),
                        second,
                        function: g.nodes[node].name.clone(),
                        file: g.nodes[node].file.clone(),
                        line: s.line,
                    });
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Pairs taken in both orders somewhere: possible deadlocks.
pub fn conflicts(order: &[Order]) -> Vec<(Order, Order)> {
    let mut out = Vec::new();
    for a in order {
        for b in order {
            if a.first == b.second && a.second == b.first && a.first < a.second {
                out.push((a.clone(), b.clone()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_types() {
        assert_eq!(
            released_type("<std::sync::poison::mutex::MutexGuard<u32> as core::ops::drop::Drop>::drop").as_deref(),
            Some("u32")
        );
        assert_eq!(
            released_type("core::ptr::drop_glue::<std::sync::poison::mutex::MutexGuard<alloc::vec::Vec<u8>>>")
                .as_deref(),
            Some("alloc::vec::Vec<u8>")
        );
        assert_eq!(
            released_type(
                "<lock_api::mutex::MutexGuard<parking_lot::raw_mutex::RawMutex, u64> as core::ops::drop::Drop>::drop"
            )
            .as_deref(),
            Some("u64")
        );
        assert_eq!(
            released_type(
                "<std::sync::poison::rwlock::RwLockReadGuard<alloc::string::String> as core::ops::drop::Drop>::drop"
            )
            .as_deref(),
            Some("alloc::string::String")
        );
        assert_eq!(
            released_type("<std::sync::poison::mutex::MutexGuard<u32> as core::ops::deref::Deref>::deref"),
            None
        );
    }
}
