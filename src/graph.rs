//! Build the graph of changed symbols, split it into connected flows, order each
//! flow for reading, and derive Mermaid diagrams.

use crate::lang::{self, Ctx, CtxKind, Kind};
use crate::resolve::{DefId, Workspace};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct KeptEdge {
    pub from: DefId,
    pub to: DefId,
    pub call: bool,
    pub byte: usize,
    pub line: usize,
    pub ctx: Vec<Ctx>,
    pub via: Option<String>,
}

/// One arrow of a sequence diagram, in the order drawn. `from` is None for the entry arrow.
pub struct Step {
    pub from: Option<DefId>,
    pub to: DefId,
    pub line: usize,
}

type Memo = HashMap<(DefId, u8), bool>;

struct Builder<'a> {
    ws: &'a mut Workspace,
    changed: &'a HashSet<DefId>,
    memo: Memo,
    kept: Vec<KeptEdge>,
    seen: HashSet<(DefId, DefId, usize)>,
}

impl Builder<'_> {
    /// Keep every edge out of `node` that ends at, or leads to, a changed symbol.
    fn expand(&mut self, node: DefId, remaining: u8) -> bool {
        let edges = self.ws.edges_from(node);
        // Paths through unchanged code must be call chains: an unchanged symbol that
        // merely mentions a changed type is not a link worth showing.
        let via_unchanged = !self.changed.contains(&node);
        let mut reached = false;
        for e in edges.iter() {
            if self.ws.is_test(e.to) || (via_unchanged && !e.call) {
                continue;
            }
            let keep = self.changed.contains(&e.to)
                || (e.call && remaining > 0 && self.reaches(e.to, remaining - 1));
            if keep {
                reached = true;
                if self.seen.insert((node, e.to, e.byte)) {
                    self.kept.push(KeptEdge { from: node, to: e.to, call: e.call, byte: e.byte, line: e.line, ctx: e.ctx.clone(), via: e.via.clone() });
                }
            }
        }
        reached
    }

    fn reaches(&mut self, node: DefId, remaining: u8) -> bool {
        if let Some(&v) = self.memo.get(&(node, remaining)) {
            return v;
        }
        self.memo.insert((node, remaining), false);
        let v = self.expand(node, remaining);
        self.memo.insert((node, remaining), v);
        v
    }
}

/// Edges between changed symbols, allowing up to `hops` unchanged symbols in between.
pub fn build(ws: &mut Workspace, changed: &HashSet<DefId>, hops: u8) -> Vec<KeptEdge> {
    let mut ordered: Vec<DefId> = changed.iter().copied().collect();
    ordered.sort();
    let mut b = Builder { ws, changed, memo: HashMap::new(), kept: Vec::new(), seen: HashSet::new() };
    for c in ordered {
        b.expand(c, hops);
    }
    b.kept
}

pub struct Component {
    /// All symbols of the flow in reading order.
    pub nodes: Vec<DefId>,
    pub roots: Vec<DefId>,
    pub edges: Vec<usize>,
}

fn find(parent: &mut Vec<usize>, mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

/// Split into weakly connected components and order each one.
pub fn components(
    ws: &Workspace,
    changed: &HashSet<DefId>,
    edges: &[KeptEdge],
    bottom_up: bool,
) -> Vec<Component> {
    let mut all: Vec<DefId> = changed.iter().copied().collect();
    all.extend(edges.iter().flat_map(|e| [e.from, e.to]));
    all.sort_by_key(|&id| (ws.path(id).to_string(), ws.def(id).start_line));
    all.dedup();
    let index: HashMap<DefId, usize> = all.iter().enumerate().map(|(i, &d)| (d, i)).collect();
    let mut parent: Vec<usize> = (0..all.len()).collect();
    for e in edges {
        let (a, b) = (find(&mut parent, index[&e.from]), find(&mut parent, index[&e.to]));
        if a != b {
            parent[a] = b;
        }
    }
    let mut groups: BTreeMap<usize, Vec<DefId>> = BTreeMap::new();
    for (i, &d) in all.iter().enumerate() {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(d);
    }

    // Per symbol: calls in source order first, then the types and constants it uses.
    let mut adj: HashMap<DefId, Vec<(usize, DefId)>> = HashMap::new();
    let mut indeg: HashMap<DefId, usize> = HashMap::new();
    const USE: usize = 1 << 40;
    for e in edges {
        let key = if e.call { e.byte } else { e.byte + USE };
        let list = adj.entry(e.from).or_default();
        match list.iter_mut().find(|(_, t)| *t == e.to) {
            Some(slot) => slot.0 = slot.0.min(key),
            None => {
                list.push((key, e.to));
                *indeg.entry(e.to).or_default() += 1;
            }
        }
    }
    for list in adj.values_mut() {
        list.sort();
    }

    let mut out = Vec::new();
    for members in groups.into_values() {
        let member_set: HashSet<DefId> = members.iter().copied().collect();
        let mut roots: Vec<DefId> =
            members.iter().copied().filter(|d| indeg.get(d).copied().unwrap_or(0) == 0).collect();
        let reach = |start: DefId| {
            let mut seen = HashSet::from([start]);
            let mut stack = vec![start];
            while let Some(n) = stack.pop() {
                for &(_, t) in adj.get(&n).map(Vec::as_slice).unwrap_or_default() {
                    if seen.insert(t) {
                        stack.push(t);
                    }
                }
            }
            seen.len()
        };
        roots.sort_by_cached_key(|&r| std::cmp::Reverse(reach(r)));

        let mut visited = HashSet::new();
        let mut order = Vec::new();
        let mut starts = roots.clone();
        starts.extend(members.iter().copied());
        for s in starts {
            if !visited.contains(&s) {
                if roots.is_empty() {
                    roots.push(s);
                }
                dfs(s, &adj, &mut visited, &mut order, bottom_up);
            }
        }
        let edge_idx = (0..edges.len()).filter(|&i| member_set.contains(&edges[i].from)).collect();
        out.push(Component { nodes: order, roots, edges: edge_idx });
    }
    out
}

fn dfs(
    n: DefId,
    adj: &HashMap<DefId, Vec<(usize, DefId)>>,
    visited: &mut HashSet<DefId>,
    order: &mut Vec<DefId>,
    post: bool,
) {
    if !visited.insert(n) {
        return;
    }
    if !post {
        order.push(n);
    }
    for &(_, t) in adj.get(&n).map(Vec::as_slice).unwrap_or_default() {
        dfs(t, adj, visited, order, post);
    }
    if post {
        order.push(n);
    }
}

pub fn display_name(ws: &Workspace, id: DefId) -> String {
    let d = ws.def(id);
    match (d.kind, &d.container) {
        (Kind::Module, _) => format!("{} (top level)", ws.path(id)),
        (Kind::Impl, _) => format!("impl {}", d.name),
        (Kind::Style, _) => format!(".{}", d.name),
        (_, Some(c)) => format!("{c}.{}", d.name),
        _ => d.name.clone(),
    }
}

/// Escape free text for Mermaid labels and messages.
pub fn mermaid_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '#' => out.push_str("#35;"),
            ';' => out.push_str("#59;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '"' => out.push_str("#quot;"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

struct Seq<'a> {
    ws: &'a Workspace,
    adj: &'a HashMap<DefId, Vec<&'a KeptEdge>>,
    status: &'a dyn Fn(DefId) -> &'static str,
    parts: Vec<String>,
    lines: Vec<String>,
    expanded: HashSet<DefId>,
    steps: Vec<Step>,
}

impl Seq<'_> {
    fn participant(&mut self, id: DefId) -> String {
        let d = self.ws.def(id);
        let label = match (d.kind, &d.container) {
            (Kind::Method, Some(c)) => c.clone(),
            (Kind::Class | Kind::Struct, _) => d.name.clone(),
            _ => lang::basename(self.ws.path(id)).to_string(),
        };
        let i = self.parts.iter().position(|p| *p == label).unwrap_or_else(|| {
            self.parts.push(label);
            self.parts.len() - 1
        });
        format!("p{i}")
    }

    fn message(&self, id: DefId) -> String {
        let d = self.ws.def(id);
        let base = match d.kind {
            Kind::Method | Kind::Function => format!("{}()", d.name),
            Kind::Class | Kind::Struct => format!("new {}()", d.name),
            Kind::Module => "top-level code".to_string(),
            _ => d.name.clone(),
        };
        match (self.status)(id) {
            "unchanged" => base,
            s => format!("{base} [{s}]"),
        }
    }

    fn line(&mut self, indent: usize, text: String) {
        self.lines.push(format!("{}{}", "  ".repeat(indent + 1), text));
    }

    fn emit(&mut self, caller: DefId, depth: usize, indent: usize) {
        let Some(edges) = self.adj.get(&caller).cloned() else { return };
        // Bit 0: the then-branch holds a relevant call; bit 1: the else-branch does.
        let mut branches: HashMap<usize, u8> = HashMap::new();
        for e in &edges {
            for c in e.ctx.iter().filter(|c| c.kind == CtxKind::If) {
                *branches.entry(c.id).or_default() |= 1 << c.branch;
            }
        }
        let mut open: Vec<Ctx> = Vec::new();
        let mut seen: HashSet<(DefId, Vec<(usize, u8)>)> = HashSet::new();
        let from = self.participant(caller);
        for e in edges {
            if !seen.insert((e.to, e.ctx.iter().map(|c| (c.id, c.branch)).collect())) {
                continue;
            }
            let mut k = 0;
            while k < open.len() && k < e.ctx.len() && open[k].id == e.ctx[k].id && open[k].branch == e.ctx[k].branch {
                k += 1;
            }
            let to_else = k < open.len() && k < e.ctx.len() && open[k].id == e.ctx[k].id;
            let keep = if to_else { k + 1 } else { k };
            while open.len() > keep {
                open.pop();
                self.line(indent + open.len(), "end".into());
            }
            if to_else {
                open[k].branch = e.ctx[k].branch;
                self.line(indent + k, "else".into());
                k += 1;
            }
            for c in &e.ctx[k..] {
                let both = branches.get(&c.id) == Some(&3);
                let (kw, label) = match c.kind {
                    CtxKind::Loop => ("loop", c.label.clone()),
                    CtxKind::If if both => ("alt", c.label.clone()),
                    CtxKind::If if c.branch == 1 => ("opt", format!("else of {}", c.label)),
                    CtxKind::If => ("opt", c.label.clone()),
                };
                self.line(indent + open.len(), format!("{kw} {}", mermaid_text(&label)));
                open.push(c.clone());
            }
            let to = self.participant(e.to);
            let msg = mermaid_text(&match (&e.via, (self.status)(e.to)) {
                // An implementation reached through an interface: name the method, then the interface.
                (Some(through), _) if through.starts_with("through ") => format!("{} {through}", self.message(e.to)),
                (Some(route), "unchanged") => route.clone(),
                (Some(route), status) => format!("{route} [{status}]"),
                _ => self.message(e.to),
            });
            self.line(indent + open.len(), format!("{from}->>{to}: {msg}"));
            self.steps.push(Step { from: Some(caller), to: e.to, line: e.line });
            if self.expanded.insert(e.to) && depth < 12 {
                self.emit(e.to, depth + 1, indent + open.len());
            }
        }
        while open.pop().is_some() {
            self.line(indent + open.len(), "end".into());
        }
    }
}

/// Static call sequence starting at `root`: calls in source order, limited to the
/// ones that lead to changed code. None when the root makes no such call.
pub fn sequence(
    ws: &Workspace,
    root: DefId,
    edges: &[&KeptEdge],
    status: &dyn Fn(DefId) -> &'static str,
) -> Option<(String, Vec<Step>)> {
    let mut adj: HashMap<DefId, Vec<&KeptEdge>> = HashMap::new();
    for e in edges.iter().filter(|e| e.call) {
        adj.entry(e.from).or_default().push(e);
    }
    for list in adj.values_mut() {
        list.sort_by_key(|e| e.byte);
    }
    let mut s = Seq { ws, adj: &adj, status, parts: Vec::new(), lines: Vec::new(), expanded: HashSet::from([root]), steps: Vec::new() };
    let entry = s.participant(root);
    let entry_msg = mermaid_text(&s.message(root));
    s.emit(root, 0, 0);
    if s.steps.is_empty() {
        return None;
    }
    s.steps.insert(0, Step { from: None, to: root, line: ws.def(root).start_line });
    let mut out = String::from("sequenceDiagram\n  participant caller as Caller\n");
    for (i, p) in s.parts.iter().enumerate() {
        out.push_str(&format!("  participant p{i} as {}\n", mermaid_text(p)));
    }
    out.push_str(&format!("  caller->>{entry}: {entry_msg}\n"));
    out.push_str(&s.lines.join("\n"));
    out.push('\n');
    Some((out, s.steps))
}
