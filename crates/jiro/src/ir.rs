//! Just enough of textual LLVM IR for effects: functions, their blocks and calls, the
//! control flow between blocks, and the debug locations that tie each instruction back to
//! source lines, through every function inlined on the way.
//!
//! The text is read line by line; nothing else from LLVM is needed.

use std::collections::HashMap;

/// One `.ll` file.
#[derive(Debug, Default)]
pub struct Module {
    pub functions: Vec<Function>,
    /// Symbols that are only declared: they live in precompiled code (std, C libraries).
    pub declared: std::collections::HashSet<String>,
    pub(crate) locations: HashMap<u32, Location>,
    pub(crate) scopes: HashMap<u32, Scope>,
    pub(crate) files: HashMap<u32, String>,
}

/// A function with a body.
#[derive(Debug)]
pub struct Function {
    /// The symbol, mangled.
    pub symbol: String,
    /// Its `DISubprogram`, if it has debug info.
    pub subprogram: Option<u32>,
    pub blocks: Vec<Block>,
}

#[derive(Debug)]
pub struct Block {
    pub label: String,
    pub insts: Vec<Inst>,
    /// Blocks control can go to next, normally.
    pub next: Vec<String>,
    /// Where an `invoke` goes when the callee unwinds.
    pub unwind: Vec<String>,
    /// Starts with a `landingpad` or `cleanuppad`: only runs while unwinding.
    pub landing: bool,
    /// Ends with `ret`.
    pub returns: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Callee {
    /// A function by its symbol.
    Direct(String),
    /// Through a pointer: a `dyn` method, a function pointer or a closure.
    Indirect,
    /// Inline assembly.
    Asm(String),
}

#[derive(Debug, Clone)]
pub struct Inst {
    pub callee: Option<Callee>,
    /// Its `DILocation`.
    pub dbg: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Location {
    pub line: u32,
    pub scope: u32,
    pub inlined_at: Option<u32>,
}

#[derive(Debug, Clone)]
pub(crate) enum Scope {
    Subprogram {
        name: String,
        linkage: Option<String>,
        file: Option<u32>,
        line: u32,
    },
    /// A lexical block, or anything else with a parent scope.
    Nested {
        parent: u32,
    },
}

/// A function as debug info describes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Subprogram {
    pub name: String,
    pub linkage: Option<String>,
    /// The source file, absolute.
    pub file: Option<String>,
    pub line: u32,
}

/// One step of an inlining chain: a function, and the line in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub subprogram: u32,
    pub line: u32,
    /// The location this frame is at; distinct per inlined copy.
    pub location: u32,
}

impl Module {
    pub fn parse(text: &str) -> Module {
        let mut m = Module::default();
        let mut func: Option<Function> = None;
        let mut block: Option<Block> = None;
        // An `invoke` continues on the next line with its two destinations.
        let mut pending_invoke = false;
        let mut file_meta: HashMap<u32, (String, String)> = HashMap::new();

        for line in text.lines() {
            if let Some(f) = func.as_mut() {
                if line.starts_with('}') {
                    if let Some(b) = block.take() {
                        f.blocks.push(b);
                    }
                    m.functions.push(func.take().expect("in a function"));
                    continue;
                }
                if line.is_empty() || line.trim_start().starts_with(';') {
                    continue;
                }
                if !line.starts_with(' ') {
                    // A block label: `name:` with an optional comment.
                    if let Some(label) = block_label(line) {
                        if let Some(b) = block.take() {
                            f.blocks.push(b);
                        }
                        block = Some(Block::new(label));
                    }
                    continue;
                }
                let b = block.get_or_insert_with(|| Block::new("start".into()));
                let inst = line.trim_start();
                if pending_invoke {
                    pending_invoke = false;
                    // `to label %a unwind label %b`
                    let labels = labels(inst);
                    if let [to, unwind, ..] = labels.as_slice() {
                        b.next.push(to.clone());
                        b.unwind.push(unwind.clone());
                    }
                    // The location is on this line too.
                    if let (Some(last), Some(dbg)) = (b.insts.last_mut(), meta_ref(inst, "!dbg !")) {
                        last.dbg = Some(dbg);
                    }
                    continue;
                }
                if inst.starts_with("landingpad") || inst.contains("= landingpad") || inst.contains("= cleanuppad") {
                    b.landing = true;
                }
                if inst == "ret void" || inst.starts_with("ret ") {
                    b.returns = true;
                }
                if is_terminator(inst) {
                    b.next.extend(labels(inst));
                }
                let callee = call_target(inst);
                if callee.is_some() && (inst.starts_with("invoke ") || inst.contains("= invoke ")) {
                    pending_invoke = true;
                }
                b.insts.push(Inst { callee, dbg: meta_ref(inst, "!dbg !") });
                continue;
            }
            if let Some(rest) = line.strip_prefix("define ") {
                if let Some(symbol) = symbol_after_at(rest) {
                    let subprogram = line.rfind("!dbg !").and_then(|i| number(&line[i + 6..]));
                    func = Some(Function { symbol, subprogram, blocks: Vec::new() });
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("declare ") {
                if let Some(symbol) = symbol_after_at(rest) {
                    m.declared.insert(symbol);
                }
                continue;
            }
            if line.starts_with('!') {
                parse_metadata(line, &mut m, &mut file_meta);
            }
        }
        for (id, (filename, directory)) in file_meta {
            let path = if filename.starts_with('/') || directory.is_empty() {
                filename
            } else {
                format!("{}/{}", directory.trim_end_matches('/'), filename)
            };
            m.files.insert(id, path);
        }
        m
    }

    /// The subprogram a scope belongs to.
    pub fn subprogram_of(&self, mut scope: u32) -> Option<u32> {
        for _ in 0..256 {
            match self.scopes.get(&scope)? {
                Scope::Subprogram { .. } => return Some(scope),
                Scope::Nested { parent } => scope = *parent,
            }
        }
        None
    }

    pub fn subprogram(&self, id: u32) -> Option<Subprogram> {
        match self.scopes.get(&id)? {
            Scope::Subprogram { name, linkage, file, line } => Some(Subprogram {
                name: name.clone(),
                linkage: linkage.clone(),
                file: file.and_then(|f| self.files.get(&f).cloned()),
                line: *line,
            }),
            Scope::Nested { .. } => None,
        }
    }

    /// The inlining chain of a location, innermost first: the function the instruction was
    /// written in, then each function it was inlined into, out to the one compiled.
    pub fn frames(&self, location: u32) -> Vec<Frame> {
        let mut out = Vec::new();
        let mut cur = Some(location);
        while let Some(id) = cur {
            let Some(loc) = self.locations.get(&id) else { break };
            if let Some(sp) = self.subprogram_of(loc.scope) {
                out.push(Frame { subprogram: sp, line: loc.line, location: id });
            }
            cur = loc.inlined_at;
            if out.len() > 512 {
                break;
            }
        }
        out
    }
}

impl Block {
    fn new(label: String) -> Block {
        Block { label, insts: Vec::new(), next: Vec::new(), unwind: Vec::new(), landing: false, returns: false }
    }
}

fn block_label(line: &str) -> Option<String> {
    let label = if let Some(q) = line.strip_prefix('"') { q.split('"').next()? } else { &line[..line.find(':')?] };
    (!label.is_empty() && !label.contains(' ')).then(|| label.to_owned())
}

fn is_terminator(inst: &str) -> bool {
    ["br ", "switch ", "indirectbr ", "callbr ", "catchswitch ", "cleanupret ", "catchret "]
        .iter()
        .any(|t| inst.starts_with(t) || inst.contains(&format!("= {t}")))
}

/// Every `label %name` in an instruction.
fn labels(inst: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = inst;
    while let Some(i) = rest.find("label %") {
        rest = &rest[i + 7..];
        let name = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.split('"').next().unwrap_or("")
        } else {
            rest.split([',', ' ', ']']).next().unwrap_or("")
        };
        out.push(name.to_owned());
    }
    out
}

/// The function a `call` or `invoke` goes to.
fn call_target(inst: &str) -> Option<Callee> {
    let at = ["call ", "invoke ", "callbr "]
        .iter()
        .filter_map(|k| {
            let i = inst.find(k)?;
            // Only the instruction itself: `call` at the start or after `= ` (or `tail `).
            let before = &inst[..i];
            let ok = before.is_empty()
                || before.ends_with("= ")
                || before.ends_with("tail ")
                || before.ends_with("musttail ")
                || before.ends_with("notail ");
            ok.then_some(i + k.len())
        })
        .min()?;
    let rest = &inst[at..];
    if let Some(i) = rest.find(" asm ") {
        let body = rest[i..].split('"').nth(1).unwrap_or("");
        return Some(Callee::Asm(body.to_owned()));
    }
    // The callee is the first `@name(` or `%name(`; attributes before it can have
    // parentheses of their own, as in `dereferenceable(24)`.
    for (open, _) in rest.match_indices('(') {
        let token = rest[..open].rsplit(' ').next().unwrap_or("");
        if let Some(sym) = token.strip_prefix('@') {
            return Some(Callee::Direct(unquote(sym)));
        }
        if token.starts_with('%') {
            return Some(Callee::Indirect);
        }
    }
    None
}

fn symbol_after_at(rest: &str) -> Option<String> {
    let at = rest.find('@')?;
    let after = &rest[at + 1..];
    let end = if let Some(q) = after.strip_prefix('"') { q.find('"').map(|e| e + 2)? } else { after.find('(')? };
    Some(unquote(&after[..end]))
}

fn unquote(s: &str) -> String {
    s.trim_matches('"').to_owned()
}

/// The number after `key` in a line.
fn meta_ref(line: &str, key: &str) -> Option<u32> {
    let i = line.find(key)?;
    number(&line[i + key.len()..])
}

fn number(s: &str) -> Option<u32> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s[..end].parse().ok()
}

/// A field like `name: "lock<u32>"` from a metadata line.
fn field_str(line: &str, key: &str) -> Option<String> {
    let pat = format!("{key}: \"");
    // The key itself, not the end of a longer one (`name` in `linkageName`).
    let i =
        line.match_indices(&pat).find(|(i, _)| matches!(line.as_bytes().get(i.wrapping_sub(1)), Some(b'(' | b' ')))?.0
            + pat.len();
    let mut bytes = Vec::new();
    let mut it = line[i..].bytes();
    while let Some(c) = it.next() {
        match c {
            b'"' => return String::from_utf8(bytes).ok(),
            // `\5C` style hex escapes.
            b'\\' => {
                let hex: Vec<u8> = it.by_ref().take(2).collect();
                if let Some(b) = std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    bytes.push(b);
                }
            }
            c => bytes.push(c),
        }
    }
    None
}

fn parse_metadata(line: &str, m: &mut Module, files: &mut HashMap<u32, (String, String)>) {
    let Some(id) = number(&line[1..]) else { return };
    let body = line.split_once(" = ").map_or("", |(_, b)| b).trim_start_matches("distinct ");
    if body.starts_with("!DILocation(") {
        let (Some(line_no), Some(scope)) = (meta_ref(body, "line: "), meta_ref(body, "scope: !")) else { return };
        m.locations.insert(id, Location { line: line_no, scope, inlined_at: meta_ref(body, "inlinedAt: !") });
    } else if body.starts_with("!DISubprogram(") {
        let name = field_str(body, "name").unwrap_or_default();
        m.scopes.insert(
            id,
            Scope::Subprogram {
                name,
                linkage: field_str(body, "linkageName"),
                file: meta_ref(body, "file: !"),
                line: meta_ref(body, ", line: ").unwrap_or(0),
            },
        );
    } else if body.starts_with("!DILexicalBlock") {
        if let Some(parent) = meta_ref(body, "scope: !") {
            m.scopes.insert(id, Scope::Nested { parent });
        }
    } else if body.starts_with("!DIFile(") {
        files.insert(
            id,
            (field_str(body, "filename").unwrap_or_default(), field_str(body, "directory").unwrap_or_default()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_targets_after_attributes_with_parentheses() {
        assert_eq!(
            call_target("%1 = call noundef align 8 dereferenceable(24) ptr @\"f\"(ptr %x)"),
            Some(Callee::Direct("f".into()))
        );
        assert_eq!(call_target("tail call void %f(ptr %x)"), Some(Callee::Indirect));
        assert_eq!(
            call_target("call void @llvm.memcpy.p0.p0.i64(ptr %a)"),
            Some(Callee::Direct("llvm.memcpy.p0.p0.i64".into()))
        );
    }

    const SAMPLE: &str = r#"
define void @f(ptr %s) unnamed_addr #3 personality ptr @rust_eh_personality !dbg !10 {
start:
  %0 = load atomic ptr, ptr %s acquire, align 8, !dbg !20
; call foo
  tail call void @lock(ptr %0), !dbg !21
  br i1 %c, label %bb2, label %"quoted.label"

bb2:                                              ; preds = %start
  invoke void @g()
          to label %done unwind label %cleanup, !dbg !21

"quoted.label":
  call void %fp(i32 1), !dbg !20
  call void asm sideeffect "svc #0x80", ""(), !dbg !20
  ret void

cleanup:
  %1 = landingpad { ptr, i32 }
          cleanup
  resume { ptr, i32 } %1

done:
  ret void
}

declare void @lock(ptr)

!1 = !DIFile(filename: "src/lib.rs", directory: "/repo")
!2 = !DIFile(filename: "/rust/std/mutex.rs", directory: "")
!10 = distinct !DISubprogram(name: "f", linkageName: "_RNvf", scope: !1, file: !1, line: 3, type: !5)
!11 = distinct !DISubprogram(name: "lock<u32>", linkageName: "_RNvlock", scope: !1, file: !2, line: 40, type: !5)
!12 = distinct !DILexicalBlock(scope: !11, file: !2, line: 41, column: 1)
!20 = !DILocation(line: 5, column: 9, scope: !10)
!21 = !DILocation(line: 42, column: 3, scope: !12, inlinedAt: !20)
"#;

    #[test]
    fn functions_blocks_and_calls() {
        let m = Module::parse(SAMPLE);
        assert_eq!(m.functions.len(), 1);
        let f = &m.functions[0];
        assert_eq!((f.symbol.as_str(), f.subprogram), ("f", Some(10)));
        let labels: Vec<&str> = f.blocks.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["start", "bb2", "quoted.label", "cleanup", "done"]);
        assert_eq!(f.blocks[0].next, ["bb2", "quoted.label"]);
        assert_eq!(
            (f.blocks[1].next.as_slice(), f.blocks[1].unwind.as_slice()),
            (&["done".to_owned()][..], &["cleanup".to_owned()][..])
        );
        assert!(f.blocks[3].landing && !f.blocks[1].landing);
        assert!(f.blocks[2].returns && !f.blocks[0].returns);
        let calls: Vec<&Callee> = f.blocks.iter().flat_map(|b| &b.insts).filter_map(|i| i.callee.as_ref()).collect();
        assert_eq!(
            calls,
            [
                &Callee::Direct("lock".into()),
                &Callee::Direct("g".into()),
                &Callee::Indirect,
                &Callee::Asm("svc #0x80".into())
            ]
        );
        assert!(m.declared.contains("lock"));
        assert_eq!(f.blocks[1].insts[0].dbg, Some(21), "an invoke's location is on its second line");
    }

    #[test]
    fn inlining_chain_through_a_lexical_block() {
        let m = Module::parse(SAMPLE);
        let frames = m.frames(21);
        let got: Vec<(u32, u32)> = frames.iter().map(|f| (f.subprogram, f.line)).collect();
        assert_eq!(got, [(11, 42), (10, 5)]);
        let sp = m.subprogram(10).unwrap();
        assert_eq!((sp.name.as_str(), sp.file.as_deref(), sp.line), ("f", Some("/repo/src/lib.rs"), 3));
        assert_eq!(m.subprogram(11).unwrap().file.as_deref(), Some("/rust/std/mutex.rs"));
    }
}
