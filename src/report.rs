//! Report model plus Markdown, HTML and JSON renderers.

use crate::git::{FileDiff, Status};
use crate::graph::{self, Component, KeptEdge, display_name, mermaid_text};
use crate::lang::Kind;
use crate::resolve::{DefId, Workspace};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

#[derive(Clone, Copy, Default)]
pub struct Change {
    pub added: usize,
    pub removed: usize,
    pub new: bool,
    /// Every hunk in it only reformats.
    pub formatting_only: bool,
}

/// Source of a symbol, for showing it next to the diagrams.
#[derive(Serialize, Clone)]
pub struct Code {
    /// Line number of the first entry in `lines`.
    pub start: usize,
    pub lines: Vec<String>,
    /// Line numbers added or modified by the PR.
    pub changed: Vec<usize>,
    /// Lines the PR removed, shown before the line number they sat above.
    pub removed: Vec<RemovedBlock>,
    pub truncated: bool,
    /// Added lines that the PR moved here from elsewhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved_from: Vec<MovedFrom>,
}

/// `count` lines from line `line` of the head file were at `file`:`from_line` at the base.
#[derive(Serialize, Clone)]
pub struct MovedFrom {
    pub line: usize,
    pub count: usize,
    pub file: String,
    pub from_line: usize,
}

/// `count` removed lines, from `offset` within their block, are now at `file`:`line`.
#[derive(Serialize, Clone)]
pub struct MovedTo {
    pub offset: usize,
    pub count: usize,
    pub file: String,
    pub line: usize,
}

/// A reference the PR deleted between two symbols that both still exist.
#[derive(Serialize, Clone)]
pub struct RemovedLink {
    pub name: String,
    /// Where the target is at the head.
    pub file: String,
    pub line: usize,
    /// Line of the reference at the base.
    pub was_line: usize,
    pub call: bool,
    #[serde(skip)]
    pub to: DefId,
}

#[derive(Serialize, Clone)]
pub struct RemovedBlock {
    pub before: usize,
    pub lines: Vec<String>,
    /// How many lines replaced them, starting at line `before`.
    pub added: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved_to: Vec<MovedTo>,
    #[serde(skip)]
    pub old_start: usize,
    /// True when nothing replaced the removed lines.
    #[serde(skip)]
    pub pure: bool,
}

/// Unchanged code that refers to a changed symbol.
#[derive(Serialize, Clone)]
pub struct Caller {
    pub name: String,
    pub file: String,
    pub line: usize,
    pub call: bool,
}

/// Before and after of a changed signature.
#[derive(Serialize, Clone)]
pub struct SigChange {
    pub before: String,
    pub after: String,
}

/// Something a reviewer should look at: level is "warn" or "note".
#[derive(Serialize, Clone)]
pub struct Flag {
    pub level: &'static str,
    pub text: String,
}

/// What is known about a changed symbol beyond its own lines.
#[derive(Clone, Default)]
pub struct Notes {
    pub callers: Vec<Caller>,
    pub callers_total: usize,
    pub signature: Option<SigChange>,
    pub flags: Vec<Flag>,
    pub removed_links: Vec<RemovedLink>,
}

pub type Callers = HashMap<DefId, Notes>;

#[derive(Serialize, Clone)]
pub struct Location {
    pub file: String,
    pub line: usize,
}

/// A symbol that existed at the base and is gone at the head.
#[derive(Serialize)]
pub struct Deleted {
    pub name: String,
    pub kind: Kind,
    pub file: String,
    pub line: usize,
    pub end_line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// Places that still mention the name (inferred by name, not exact).
    pub mentions: Vec<Location>,
    pub mentions_total: usize,
    /// Its code as it was, so the report can show what went.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct Sym {
    pub name: String,
    pub kind: Kind,
    pub file: String,
    pub line: usize,
    pub end_line: usize,
    /// "new", "changed" or "unchanged" (context only).
    pub status: &'static str,
    pub added: usize,
    pub removed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// Unchanged symbols outside the PR that refer to this one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub callers: Vec<Caller>,
    pub callers_total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<SigChange>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub formatting_only: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_links: Vec<RemovedLink>,
}

#[derive(Serialize)]
pub struct FlowEdge {
    pub from: usize,
    pub to: usize,
    pub call: bool,
    /// Lines in `from` where it refers to `to`.
    pub lines: Vec<usize>,
    /// Set when the link is an HTTP request matched to its route handler.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// One arrow of a sequence diagram: indexes into the flow's symbols.
#[derive(Serialize)]
pub struct SeqStep {
    pub from: Option<usize>,
    pub to: usize,
    pub line: usize,
}

#[derive(Serialize)]
pub struct Sequence {
    pub entry: String,
    pub mermaid: String,
    pub steps: Vec<SeqStep>,
}

#[derive(Serialize)]
pub struct Flow {
    /// How much there is to check: warnings weigh most, then notes and outside callers.
    pub risk: usize,
    pub title: String,
    pub changed: usize,
    pub files: usize,
    /// In reading order.
    pub symbols: Vec<Sym>,
    pub edges: Vec<FlowEdge>,
    pub flowchart: String,
    pub sequences: Vec<Sequence>,
    pub tests: Vec<String>,
    /// Test files that refer directly to a changed symbol of this flow, changed or not.
    pub run_tests: Vec<String>,
}

#[derive(Serialize)]
pub struct UnlinkedRequest {
    pub file: String,
    pub line: usize,
    pub method: String,
    pub path: String,
    pub reason: String,
    pub symbol: String,
}

#[derive(Serialize)]
pub struct OtherFile {
    pub path: String,
    pub status: Status,
    pub added: usize,
    pub removed: usize,
    pub note: String,
    /// What a file that only lost lines lost (all of it, for a deleted file), up to 400 lines.
    /// Separate places are divided by a "⋯" line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_code: Vec<String>,
    /// First changed line, for opening the diff there.
    pub line: usize,
}

/// Issue key found in the branch name, such as ABC-123.
#[derive(Serialize)]
pub struct Ticket {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Serialize)]
pub struct Report {
    /// Branch being analysed, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<Ticket>,
    /// Absolute path of the repository, for editor links.
    pub root: String,
    /// URL scheme for editor links ("vscode", "cursor"), or empty for none.
    pub editor: String,
    pub base: String,
    pub head: String,
    /// "scip", "editor", "names" or "scip+names".
    pub resolution: String,
    pub hops: u8,
    pub order: &'static str,
    pub files_changed: usize,
    pub symbols_changed: usize,
    pub flows: Vec<Flow>,
    pub isolated: Vec<Sym>,
    pub tests: Vec<Sym>,
    /// Test files that refer directly to one of the isolated changes.
    pub isolated_run_tests: Vec<String>,
    /// For each test file in the lists above, the first line where it refers to changed code.
    pub test_lines: std::collections::BTreeMap<String, usize>,
    pub deleted: Vec<Deleted>,
    /// Requests in changed code that did not link to a route handler.
    pub unlinked_requests: Vec<UnlinkedRequest>,
    pub other_files: Vec<OtherFile>,
    /// For each file the PR modifies, how it changed in the year before.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub history: std::collections::BTreeMap<String, crate::git::History>,
}

pub fn status_of(changes: &HashMap<DefId, Change>, id: DefId) -> &'static str {
    match changes.get(&id) {
        Some(c) if c.new => "new",
        Some(_) => "changed",
        None => "unchanged",
    }
}

pub fn sym(ws: &Workspace, changes: &HashMap<DefId, Change>, callers: &Callers, id: DefId) -> Sym {
    let d = ws.def(id);
    let c = changes.get(&id).copied().unwrap_or_default();
    let notes = callers.get(&id).cloned().unwrap_or_default();
    Sym {
        name: display_name(ws, id),
        kind: d.kind,
        file: ws.path(id).to_string(),
        line: d.start_line,
        end_line: d.end_line,
        status: status_of(changes, id),
        added: c.added,
        removed: c.removed,
        code: None,
        callers: notes.callers,
        callers_total: notes.callers_total,
        signature: notes.signature,
        flags: notes.flags,
        formatting_only: c.formatting_only,
        removed_links: notes.removed_links,
    }
}

const MAX_CODE_LINES: usize = 600;

/// Fill in the source of each symbol from the analysed revision.
pub fn attach_code(
    ws: &mut Workspace,
    added: &HashMap<String, HashSet<usize>>,
    removed: &HashMap<String, Vec<RemovedBlock>>,
    moved: &HashMap<String, Vec<MovedFrom>>,
    syms: &mut [Sym],
) {
    let mut cache: HashMap<String, Option<Vec<String>>> = HashMap::new();
    for s in syms {
        let lines = cache.entry(s.file.clone()).or_insert_with(|| ws.read_lines(&s.file));
        let Some(lines) = lines else { continue };
        let end = s.end_line.min(lines.len());
        if s.line == 0 || s.line > end {
            continue;
        }
        let shown_end = end.min(s.line + MAX_CODE_LINES - 1);
        let changed = added
            .get(&s.file)
            .map(|set| (s.line..=shown_end).filter(|l| set.contains(l)).collect())
            .unwrap_or_default();
        let removed = removed
            .get(&s.file)
            .map(|blocks| {
                // A deletion just past the end is shown only when it took a call of this symbol's with it.
                let lost = |b: &RemovedBlock| s.removed_links.iter().any(|l| (b.old_start..b.old_start + b.lines.len()).contains(&l.was_line));
                blocks
                    .iter()
                    .filter(|b| (b.before > s.line || (!b.pure && b.before == s.line)) && (b.before <= shown_end || (shown_end == end && b.before == end + 1 && lost(b))))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let moved_from = moved
            .get(&s.file)
            .map(|m| m.iter().filter(|m| m.line <= shown_end && m.line + m.count > s.line).cloned().collect())
            .unwrap_or_default();
        s.code = Some(Code {
            start: s.line,
            lines: lines[s.line - 1..shown_end].to_vec(),
            changed,
            removed,
            truncated: shown_end < end,
            moved_from,
        });
    }
}

const MAX_SEQUENCES: usize = 4;

/// (from, to, is call) for each removed link whose two ends are both in the flow.
fn removed_arrows(symbols: &[Sym], index: &HashMap<DefId, usize>) -> Vec<(usize, usize, bool)> {
    symbols
        .iter()
        .enumerate()
        .flat_map(|(f, s)| s.removed_links.iter().filter_map(move |l| index.get(&l.to).map(|&t| (f, t, l.call))))
        .collect()
}

pub fn flow(
    ws: &Workspace,
    changes: &HashMap<DefId, Change>,
    callers: &Callers,
    comp: &Component,
    edges: &[KeptEdge],
    tests: Vec<String>,
    run_tests: Vec<String>,
) -> Flow {
    let index: HashMap<DefId, usize> = comp.nodes.iter().enumerate().map(|(i, &d)| (d, i)).collect();
    let symbols: Vec<Sym> = comp.nodes.iter().map(|&id| sym(ws, changes, callers, id)).collect();

    let mut pairs: Vec<(usize, usize, bool, Vec<usize>, Option<String>)> = Vec::new();
    for &i in &comp.edges {
        let e = &edges[i];
        let (f, t) = (index[&e.from], index[&e.to]);
        match pairs.iter_mut().find(|p| p.0 == f && p.1 == t) {
            Some(p) => {
                p.2 |= e.call;
                p.3.push(e.line);
                p.4 = p.4.take().or_else(|| e.via.clone());
            }
            None => pairs.push((f, t, e.call, vec![e.line], e.via.clone())),
        }
    }
    pairs.sort();
    for p in &mut pairs {
        p.3.sort();
        p.3.dedup();
    }

    // Flowchart, one subgraph per file.
    let mut chart = String::from("flowchart TD\n");
    let mut files: Vec<&str> = Vec::new();
    for s in &symbols {
        if !files.contains(&s.file.as_str()) {
            files.push(&s.file);
        }
    }
    for (fi, file) in files.iter().enumerate() {
        let _ = writeln!(chart, "  subgraph f{fi}[\"{}\"]", mermaid_text(file));
        for (i, s) in symbols.iter().enumerate().filter(|(_, s)| s.file == *file) {
            let _ = writeln!(chart, "    n{i}[\"{}. {}\"]", i + 1, mermaid_text(&s.name));
        }
        chart.push_str("  end\n");
    }
    for (f, t, call, _, via) in &pairs {
        let arrow = if *call { "-->" } else { "-.->" };
        match via {
            Some(route) => {
                let _ = writeln!(chart, "  n{f} {arrow}|\"{}\"| n{t}", mermaid_text(route));
            }
            None => {
                let _ = writeln!(chart, "  n{f} {arrow} n{t}");
            }
        }
    }
    // Calls the PR removed, drawn last so the links can be coloured by position.
    for (link, (f, t, call)) in (pairs.len()..).zip(removed_arrows(&symbols, &index)) {
        let _ = writeln!(chart, "  n{f} -.->|\"{}\"| n{t}", if call { "no longer calls" } else { "no longer uses" });
        let _ = writeln!(chart, "  linkStyle {link} stroke:#e03131,color:#e03131");
    }
    chart.push_str("  classDef new fill:#d3f9d8,stroke:#2b8a3e,color:#000\n");
    chart.push_str("  classDef changed fill:#fff3bf,stroke:#e67700,color:#000\n");
    chart.push_str("  classDef unchanged fill:#f1f3f5,stroke:#868e96,color:#000,stroke-dasharray:4 3\n");
    for status in ["new", "changed", "unchanged"] {
        let ids: Vec<String> =
            symbols.iter().enumerate().filter(|(_, s)| s.status == status).map(|(i, _)| format!("n{i}")).collect();
        if !ids.is_empty() {
            let _ = writeln!(chart, "  class {} {status}", ids.join(","));
        }
    }

    let comp_edges: Vec<&KeptEdge> = comp.edges.iter().map(|&i| &edges[i]).collect();
    let status = |id: DefId| status_of(changes, id);
    let sequences = comp
        .roots
        .iter()
        .filter_map(|&r| {
            graph::sequence(ws, r, &comp_edges, &status).map(|(mermaid, steps)| Sequence {
                entry: display_name(ws, r),
                mermaid,
                steps: steps
                    .iter()
                    .map(|s| SeqStep { from: s.from.map(|f| index[&f]), to: index[&s.to], line: s.line })
                    .collect(),
            })
        })
        .take(MAX_SEQUENCES)
        .collect();

    let title = comp.roots.first().map(|&r| display_name(ws, r)).unwrap_or_default();
    Flow {
        risk: symbols.iter().map(risk).sum(),
        title,
        changed: symbols.iter().filter(|s| s.status != "unchanged").count(),
        files: files.len(),
        symbols,
        edges: pairs.into_iter().map(|(from, to, call, lines, via)| FlowEdge { from, to, call, lines, via }).collect(),
        flowchart: chart,
        sequences,
        tests,
        run_tests,
    }
}

/// Review weight of one symbol.
pub fn risk(s: &Sym) -> usize {
    let warns = s.flags.iter().filter(|f| f.level == "warn").count();
    warns * 10 + (s.flags.len() - warns) * 3 + s.callers_total.min(5)
}

pub fn other_file(d: &FileDiff, note: &str) -> OtherFile {
    let removed_code = if d.added == 0 && !d.binary {
        let sep = |i: usize| (i > 0).then(|| "⋯".to_string());
        d.hunks.iter().enumerate().flat_map(|(i, h)| sep(i).into_iter().chain(h.removed.iter().cloned())).take(400).collect()
    } else {
        Vec::new()
    };
    let line = d.hunks.first().map_or(1, |h| h.new_start.max(1));
    OtherFile { path: d.path.clone(), status: d.status, added: d.added, removed: d.removed, note: note.to_string(), removed_code, line }
}

/// Paths of changed test files that reference any symbol in `nodes`.
pub fn tests_touching(ws: &mut Workspace, tests: &[DefId], nodes: &HashSet<DefId>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for &t in tests {
        let first = ws.edges_from(t).iter().filter(|e| nodes.contains(&e.to)).map(|e| e.line).min();
        if let Some(line) = first {
            let p = ws.path(t).to_string();
            ws.note_test_line(&p, line);
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

fn callers_line(s: &Sym) -> Option<String> {
    if s.callers.is_empty() {
        return None;
    }
    let list: Vec<String> = s.callers.iter().map(|c| format!("`{}` (`{}:{}`)", c.name, c.file, c.line)).collect();
    let more = if s.callers_total > s.callers.len() { format!(" and {} more", s.callers_total - s.callers.len()) } else { String::new() };
    Some(format!("Also used by unchanged code: {}{more}", list.join(", ")))
}

fn removed_link_line(l: &RemovedLink) -> String {
    format!("No longer {} `{}` (`{}:{}`)", if l.call { "calls" } else { "uses" }, l.name, l.file, l.line)
}

const FORMATTING: &str = " · formatting only";

fn delta(added: usize, removed: usize) -> String {
    format!("+{added} −{removed}")
}

fn location(s: &Sym) -> String {
    if s.end_line > s.line { format!("{}:{}-{}", s.file, s.line, s.end_line) } else { format!("{}:{}", s.file, s.line) }
}

fn resolution_note(r: &Report) -> &'static str {
    match r.resolution.as_str() {
        "scip" => "References resolved from the SCIP index (exact).",
        "editor" => "References resolved by the editor's language server (exact).",
        "scip+names" => {
            "References resolved from the SCIP index where it covers a file, and by name matching elsewhere (inferred)."
        }
        _ => {
            "References resolved by name matching (inferred): links can be missing or wrong where names collide. Supply a SCIP index for exact results."
        }
    }
}

fn order_note(r: &Report) -> &'static str {
    if r.order == "bottom-up" { "dependencies before the code that uses them" } else { "callers before the code they use" }
}

pub fn markdown(r: &Report) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# PR flow: `{}` → `{}`\n", r.base, r.head);
    let _ = writeln!(
        o,
        "**{} files changed · {} symbols changed · {} connected flow{}**\n",
        r.files_changed,
        r.symbols_changed,
        r.flows.len(),
        if r.flows.len() == 1 { "" } else { "s" }
    );
    let _ = writeln!(o, "{}\n", resolution_note(r));
    if let Some(t) = &r.ticket {
        let _ = match &t.url {
            Some(url) => writeln!(o, "Ticket: [{}]({url})\n", t.key),
            None => writeln!(o, "Ticket: {}\n", t.key),
        };
    }

    for (i, f) in r.flows.iter().enumerate() {
        let _ = writeln!(o, "## Flow {}: `{}`\n", i + 1, f.title);
        let _ = writeln!(o, "{} changed symbols across {} file{}.\n", f.changed, f.files, if f.files == 1 { "" } else { "s" });
        let _ = writeln!(o, "**Reading order** ({})\n", order_note(r));
        for (n, s) in f.symbols.iter().enumerate() {
            if s.status == "unchanged" {
                let _ = writeln!(o, "{}. *`{}`* · {} · `{}` · unchanged, shown for context", n + 1, s.name, kind(s.kind), location(s));
            } else {
                let _ = writeln!(
                    o,
                    "{}. `{}` · {} · `{}` · {} ({}){}",
                    n + 1,
                    s.name,
                    kind(s.kind),
                    location(s),
                    s.status,
                    delta(s.added, s.removed),
                    if s.formatting_only { FORMATTING } else { "" }
                );
                for l in &s.removed_links {
                    let _ = writeln!(o, "   - {}", removed_link_line(l));
                }
                for flag in &s.flags {
                    let _ = writeln!(o, "   - {}{}", if flag.level == "warn" { "**Check:** " } else { "" }, flag.text);
                }
                if let Some(sig) = &s.signature {
                    let _ = writeln!(o, "   - Signature was `{}`, now `{}`", sig.before, sig.after);
                }
                if let Some(line) = callers_line(s) {
                    let _ = writeln!(o, "   - {line}");
                }
            }
        }
        if !f.tests.is_empty() {
            let list: Vec<String> = f.tests.iter().map(|t| format!("`{t}`")).collect();
            let _ = writeln!(o, "\n**Changed tests that exercise this flow:** {}", list.join(", "));
        }
        if !f.run_tests.is_empty() {
            let list: Vec<String> = f.run_tests.iter().map(|t| format!("`{t}`")).collect();
            let _ = writeln!(o, "\n**Tests to run for this flow:** {}", list.join(", "));
        }
        let gone = if f.flowchart.contains("linkStyle") { ", red dotted = removed by this PR" } else { "" };
        let _ = writeln!(o, "\n**Dependencies** (solid = calls, dotted = uses{gone}; green = new, yellow = changed, grey = unchanged)\n");
        let _ = writeln!(o, "```mermaid\n{}```\n", f.flowchart);
        for s in &f.sequences {
            let _ = writeln!(o, "**Call sequence from `{}`** (static: what can happen, in source order)\n", s.entry);
            let _ = writeln!(o, "```mermaid\n{}```\n", s.mermaid);
        }
    }

    if !r.isolated.is_empty() {
        let _ = writeln!(o, "## Isolated changes\n\nNot connected to any other changed symbol.\n");
        let _ = writeln!(o, "| Symbol | Kind | Location | Change |\n|---|---|---|---|");
        for s in &r.isolated {
            let mut used = callers_line(s).map(|l| format!("<br>{l}")).unwrap_or_default();
            for flag in &s.flags {
                used.push_str(&format!("<br>{}{}", if flag.level == "warn" { "**Check:** " } else { "" }, flag.text));
            }
            for l in &s.removed_links {
                used.push_str(&format!("<br>{}", removed_link_line(l)));
            }
            let fmt = if s.formatting_only { FORMATTING } else { "" };
            let _ = writeln!(o, "| `{}` | {} | `{}` | {} ({}){fmt}{used} |", s.name, kind(s.kind), location(s), s.status, delta(s.added, s.removed));
        }
        o.push('\n');
    }
    if !r.deleted.is_empty() {
        let _ = writeln!(o, "## Removed symbols\n\n| Symbol | Kind | Was at | Note |\n|---|---|---|---|");
        for d in &r.deleted {
            let note = match (&d.moved_to, d.mentions_total) {
                (Some(to), _) => format!("moved to `{to}`"),
                (None, 0) => "no remaining mentions found".to_string(),
                (None, n) => {
                    let list: Vec<String> = d.mentions.iter().map(|m| format!("`{}:{}`", m.file, m.line)).collect();
                    let more = if n > d.mentions.len() { format!(" and {} more", n - d.mentions.len()) } else { String::new() };
                    format!("**possibly still referenced** at {}{more}", list.join(", "))
                }
            };
            let _ = writeln!(o, "| `{}` | {} | `{}:{}` | {note} |", d.name, kind(d.kind), d.file, d.line);
        }
        o.push('\n');
    }
    if !r.tests.is_empty() {
        let _ = writeln!(o, "## Changed tests\n\n| Symbol | Location | Change |\n|---|---|---|");
        for s in &r.tests {
            let fmt = if s.formatting_only { FORMATTING } else { "" };
            let _ = writeln!(o, "| `{}` | `{}` | {} ({}){fmt} |", s.name, location(s), s.status, delta(s.added, s.removed));
        }
        o.push('\n');
    }
    if !r.unlinked_requests.is_empty() {
        let _ = writeln!(o, "## Requests not linked\n\n| Request | In | Reason |\n|---|---|---|");
        for u in &r.unlinked_requests {
            let req = if u.path.is_empty() { format!("{} (runtime URL)", u.method) } else { format!("{} {}", u.method, u.path) };
            let _ = writeln!(o, "| `{req}` | `{}` (`{}:{}`) | {} |", u.symbol, u.file, u.line, u.reason);
        }
        o.push('\n');
    }
    if !r.other_files.is_empty() {
        let _ = writeln!(o, "## Other files\n\n| File | Change | Note |\n|---|---|---|");
        for f in &r.other_files {
            let _ = writeln!(o, "| `{}` | {} | {} |", f.path, delta(f.added, f.removed), f.note);
        }
        o.push('\n');
    }
    o
}

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::Module => "top-level code",
        Kind::Function => "function",
        Kind::Method => "method",
        Kind::Class => "class",
        Kind::Struct => "struct",
        Kind::Interface => "interface",
        Kind::Trait => "trait",
        Kind::Type => "type",
        Kind::Enum => "enum",
        Kind::Const => "const",
        Kind::Namespace => "namespace",
        Kind::Impl => "impl block",
        Kind::Style => "style rule",
        Kind::Key => "YAML key",
        Kind::Block => "Terraform block",
        Kind::Property => "property",
    }
}

/// Interactive HTML: the report data embedded as JSON plus a small viewer.
pub fn html(r: &Report) -> String {
    let data = serde_json::to_string(r).unwrap_or_else(|_| "{}".into()).replace("</", "<\\/");
    include_str!("report.html").replace("/*PRFLOW_DATA*/", &data)
}
