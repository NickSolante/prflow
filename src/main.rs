//! prflow: show how the changes in a pull request connect.
//!
//! Maps diff hunks to the symbols they touch, links those symbols by the references
//! between them, and prints each connected group as an ordered flow with diagrams.
//! Changes that connect to nothing are listed flat.

mod autoindex;
mod git;
mod graph;
mod lang;
mod openapi;
mod report;
mod resolve;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use report::{Change, Report};
use resolve::{DefId, ScipIndex, Workspace};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Format {
    Markdown,
    Html,
    Json,
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Editor {
    Vscode,
    Cursor,
    None,
}

#[derive(Clone, Copy, ValueEnum, PartialEq)]
enum Order {
    /// Entry points first, then what they call.
    TopDown,
    /// Dependencies first, then the code that uses them.
    BottomUp,
}

#[derive(Parser)]
#[command(version, about = "Show how the changes in a pull request connect, without AI.")]
struct Cli {
    /// Repository to analyse.
    #[arg(short = 'C', long, default_value = ".")]
    repo: PathBuf,
    /// Branch or commit the PR targets. Guessed from origin/HEAD, main or master when omitted.
    #[arg(long)]
    base: Option<String>,
    /// Compare with the base commit itself, not with the point where the branch split from it.
    /// For "what changed since this commit", such as since a review.
    #[arg(long)]
    exact_base: bool,
    /// Commit to analyse. Defaults to the working tree, uncommitted changes included.
    #[arg(long)]
    head: Option<String>,
    /// SCIP index of the head revision, for exact reference resolution. Repeatable.
    /// Use `auto` to have prflow build one and cache it per commit.
    #[arg(long)]
    scip: Vec<PathBuf>,
    /// Directory, relative to the repository root, that paths in the SCIP index are relative to.
    #[arg(long)]
    scip_root: Option<String>,
    /// How many unchanged symbols may sit between two changed ones and still link them.
    #[arg(long, default_value_t = 1)]
    hops: u8,
    #[arg(long, value_enum, default_value = "top-down")]
    order: Order,
    #[arg(short, long, value_enum, default_value = "markdown")]
    format: Format,
    /// Editor that line links in the HTML report open.
    #[arg(long, value_enum, default_value = "vscode")]
    editor: Editor,
    /// Reference answers from an editor's language server, as JSON (see --emit-queries).
    #[arg(long, conflicts_with = "scip")]
    links: Option<PathBuf>,
    /// Print the positions an editor should resolve for --links, as JSON, then stop.
    /// With -o, also write the report matched by name to that file.
    #[arg(long)]
    emit_queries: bool,
    /// Link for the issue key found in the branch name, with {key} where the key goes,
    /// for example https://example.atlassian.net/browse/{key}.
    #[arg(long)]
    ticket_url: Option<String>,
    /// Extra text to look for an issue key in when the branch name has none, such as the pull request title.
    #[arg(long)]
    ticket_from: Option<String>,
    /// Print how long each stage took to standard error.
    #[arg(long)]
    timings: bool,
    /// Write to a file instead of standard output.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let started = std::time::Instant::now();
    let mut last = started;
    let mut lap = |stage: &str| {
        if cli.timings {
            let now = std::time::Instant::now();
            eprintln!("prflow: {stage:<28} {:>7.0} ms", (now - last).as_secs_f64() * 1000.0);
            last = now;
        }
    };
    let root = git::toplevel(&cli.repo).context("not inside a git repository")?;
    let base = match &cli.base {
        Some(b) => b.clone(),
        None => git::default_base(&root)?,
    };
    let from = if cli.exact_base {
        git::run_git(&root, &["rev-parse", "--verify", &format!("{base}^{{commit}}")])
            .with_context(|| format!("{base} is not a commit in this repository"))?
            .trim()
            .to_string()
    } else {
        git::merge_base(&root, &base, cli.head.as_deref().unwrap_or("HEAD"))?
    };
    let diffs = git::diff(&root, &from, cli.head.as_deref())?;
    let history = git::history(&root, &from, &diffs);

    let mut scip_files = Vec::new();
    for f in &cli.scip {
        if f.as_os_str() == "auto" {
            match autoindex::ensure(&root, cli.head.as_deref()) {
                Ok(path) => scip_files.push(path),
                Err(e) => eprintln!("warning: could not build a SCIP index ({e:#}); falling back to name matching"),
            }
        } else {
            scip_files.push(f.clone());
        }
    }
    let scip = if let Some(path) = &cli.links {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let links: resolve::Links = serde_json::from_str(&text).context("--links is not valid JSON")?;
        Some(ScipIndex::from_links(links))
    } else if scip_files.is_empty() {
        None
    } else {
        let idx = ScipIndex::load(&scip_files, &root, cli.scip_root.as_deref())?;
        if idx.doc_count() == 0 {
            eprintln!("warning: the SCIP index contains no documents");
        }
        Some(idx)
    };
    lap("diff and index load");
    let mut ws = Workspace::new(git::Source::new(&root, cli.head.as_deref()), scip);
    ws.scan_all = cli.hops > 0;
    ws.seed = diffs.iter().filter(|d| d.status != git::Status::Deleted).map(|d| d.path.clone()).collect();

    // What the changed files looked like before: tells new symbols from changed ones, and
    // later serves removed symbols and signature changes.
    let before = parse_base(&root, &from, &diffs);

    // Attribute every changed line to the symbol that holds it.
    let mut changes: HashMap<DefId, Change> = HashMap::new();
    let mut added_lines: HashMap<String, HashSet<usize>> = HashMap::new();
    let mut removed_blocks: HashMap<String, Vec<report::RemovedBlock>> = HashMap::new();
    let mut other = Vec::new();
    let mut scip_missed = 0;
    // Blocks that moved, seen from where they arrived; `moved` itself marks where they left.
    let moved = git::moved_blocks(&diffs);
    let mut moved_from: HashMap<String, Vec<report::MovedFrom>> = HashMap::new();
    for m in &moved {
        moved_from.entry(m.to_file.clone()).or_default().push(report::MovedFrom { line: m.to_line, count: m.len, file: m.from_file.clone(), from_line: m.from_line });
    }
    for d in &diffs {
        if d.status == git::Status::Deleted {
            other.push(report::other_file(d, "deleted"));
            continue;
        }
        if d.binary {
            other.push(report::other_file(d, "binary"));
            continue;
        }
        let renamed = d.old_path.as_ref().map(|p| format!("renamed from {p}"));
        let Some(f) = ws.load(&d.path) else {
            other.push(report::other_file(d, renamed.as_deref().unwrap_or("not a supported source file")));
            continue;
        };
        if ws.scip.as_ref().is_some_and(|s| !s.covers(&d.path)) {
            scip_missed += 1;
        }
        let file = &ws.files[f as usize];
        let mut touched: HashMap<usize, Change> = HashMap::new();
        let added = added_lines.entry(d.path.clone()).or_default();
        let removed = removed_blocks.entry(d.path.clone()).or_default();
        for h in &d.hunks {
            if !h.removed.is_empty() {
                let before = if h.new_count > 0 { h.new_start } else { h.new_start + 1 };
                let old_path = d.old_path.as_ref().unwrap_or(&d.path);
                let moved_to = moved
                    .iter()
                    .filter(|m| m.from_file == *old_path && (h.old_start..h.old_start + h.removed.len()).contains(&m.from_line))
                    .map(|m| report::MovedTo { offset: m.from_line - h.old_start, count: m.len, file: m.to_file.clone(), line: m.to_line })
                    .collect();
                removed.push(report::RemovedBlock { old_start: h.old_start, before, lines: h.removed.clone(), added: h.new_count, moved_to, pure: h.new_count == 0 });
            }
            added.extend((h.new_start..h.new_start + h.new_count).filter(|l| !h.blank_new.contains(l)));
            for line in (h.new_start..h.new_start + h.new_count).filter(|l| !h.blank_new.contains(l)) {
                let def = file.def_at_line(line).or(file.is_toplevel_code(line).then_some(0));
                if let Some(def) = def {
                    touched.entry(def).or_default().added += 1;
                }
            }
            if h.old_nonblank > 0 {
                // Top-level code (an export, a statement) counts as the file's top level, as added lines do.
                let at = |l: usize| file.def_at_line(l).or(file.is_toplevel_code(l).then_some(0));
                let def = if h.new_count > 0 {
                    at(h.new_start)
                } else {
                    // Pure deletion between new_start and new_start + 1.
                    at(h.new_start).filter(|&a| at(h.new_start + 1) == Some(a))
                };
                if let Some(def) = def {
                    touched.entry(def).or_default().removed += h.old_nonblank;
                }
            }
        }
        // A changed impl block or namespace whose changes sit in its members adds nothing.
        let wrappers: Vec<usize> = touched
            .keys()
            .copied()
            .filter(|&w| {
                let wd = &file.defs[w];
                let has_member = touched.keys().any(|&o| {
                    o != w && o != 0 && file.defs[o].start_byte >= wd.start_byte && file.defs[o].end_byte <= wd.end_byte
                });
                // A class whose own changed lines are only its opening and closing ones is a wrapper too.
                let shell = matches!(wd.kind, lang::Kind::Class | lang::Kind::Trait) && touched[&w].added + touched[&w].removed <= 2;
                has_member && (matches!(wd.kind, lang::Kind::Impl | lang::Kind::Namespace | lang::Kind::Key) || shell)
            })
            .collect();
        for w in wrappers {
            touched.remove(&w);
        }
        // The hunks that do more than reformat: they keep a symbol from being marked as formatting only.
        let mut strings = None;
        let real: Vec<&git::Hunk> = d
            .hunks
            .iter()
            .filter(|h| {
                if !git::formatting_only(&h.removed, &h.inserted, &d.path) {
                    return true;
                }
                // Whitespace inside a multi-line string is part of its value.
                let strings = strings.get_or_insert_with(|| {
                    let src = ws.read_lines(&d.path).unwrap_or_default().join("\n");
                    lang::multiline_string_lines(ws.files[f as usize].lang, src.as_bytes())
                });
                (h.new_start..h.new_start + h.new_count.max(1)).any(|l| strings.contains(&l))
            })
            .collect();
        let file = &ws.files[f as usize];
        if touched.is_empty() {
            let note = match (&renamed, d.added + d.removed) {
                (Some(r), _) => r.clone(),
                (None, 0) => "mode change only".to_string(),
                (None, _) if d.added == 0 => "code removed, no remaining symbol touched".to_string(),
                _ => "imports or comments only".to_string(),
            };
            other.push(report::other_file(d, &note));
        }
        for (def, mut c) in touched {
            let dd = &file.defs[def];
            let span = dd.end_line - dd.start_line + 1;
            // New means it was not there before. Line counts alone mislead when git pairs a
            // new function's lines with unrelated removed ones.
            c.new = d.status == git::Status::Added
                || match before.get(&d.path) {
                    Some((_, old)) if def != 0 => {
                        !old.defs.iter().any(|o| o.name == dd.name && o.container == dd.container && o.kind == dd.kind)
                    }
                    _ => def != 0 && c.removed == 0 && c.added >= span,
                };
            // A deletion sits after line `new_start`; counting it against the symbol that ends there is the safe side.
            c.formatting_only = !c.new
                && !real.iter().any(|h| h.new_start <= dd.end_line && h.new_start + h.new_count.max(1) > dd.start_line);
            changes.insert((f, def as u32), c);
        }
    }
    if scip_missed > 0 {
        eprintln!(
            "warning: {scip_missed} changed source file(s) are not in the SCIP index; they fall back to name matching. \
If the index was built in a subdirectory, pass --scip-root."
        );
    }

    lap("parse changed files");
    if cli.emit_queries {
        ws.ensure_all();
        println!("{}", serde_json::to_string(&queries(&ws, &changes, &root))?);
        // With -o, also write the report matched by name, so an editor can show it while it answers the queries.
        if cli.output.is_none() {
            return Ok(());
        }
    }
    ws.sampled = changes.keys().copied().collect();

    // Routes, stylesheets, reverse lookups and removed links need the whole repository parsed.
    ws.ensure_all();
    let mut removed_links = find_removed_links(&mut ws, &before, &diffs, &mut changes);
    // A file listed as touching no symbol does, if a symbol in it lost a call.
    other.retain(|o| o.note != "code removed, no remaining symbol touched" || !removed_links.keys().any(|&id| ws.path(id) == o.path));

    let (mut tests, changed): (Vec<DefId>, Vec<DefId>) = changes.keys().copied().partition(|&id| ws.is_test(id));
    tests.sort_by_key(|&id| (ws.path(id).to_string(), id.1));
    let changed: HashSet<DefId> = changed.into_iter().collect();
    let edges = graph::build(&mut ws, &changed, cli.hops);
    lap("scan repository and link");
    let comps = graph::components(&ws, &changed, &edges, cli.order == Order::BottomUp);

    let mut in_graph = changed.clone();
    in_graph.extend(edges.iter().flat_map(|e| [e.from, e.to]));
    let mut callers: report::Callers = HashMap::new();
    let mut test_refs: HashMap<DefId, usize> = HashMap::new();
    let mut targets: Vec<DefId> =
        changed.iter().copied().filter(|id| !changes[id].new && ws.def(*id).kind != lang::Kind::Module).collect();
    targets.sort();
    for &t in &targets {
        let (found, total, in_tests) = ws.callers_of(t, &in_graph, 8);
        test_refs.insert(t, in_tests);
        if total > 0 {
            let list = found
                .into_iter()
                .map(|(c, line, call)| report::Caller {
                    name: graph::display_name(&ws, c),
                    file: ws.path(c).to_string(),
                    line,
                    call,
                })
                .collect();
            callers.insert(t, report::Notes { callers: list, callers_total: total, ..Default::default() });
        }
    }
    lap("outside callers");

    let deleted = find_deleted(&mut ws, &before, &diffs, &changes);

    // Everything a changed test refers to counts as exercised by this PR.
    let mut tested: HashSet<DefId> = HashSet::new();
    for &t in &tests {
        tested.extend(ws.edges_from(t).iter().map(|e| e.to));
    }
    for &id in &targets {
        let def = ws.def(id).clone();
        let mut notes = callers.remove(&id).unwrap_or_default();
        let outside = notes.callers_total;
        let people = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        if let (Some(now), Some((_, old))) = (&def.signature, before.get(ws.path(id))) {
            let was = old
                .defs
                .iter()
                .find(|o| o.name == def.name && o.container == def.container && o.kind == def.kind)
                .and_then(|o| o.signature.as_ref());
            if let Some(was) = was.filter(|w| lang::signature_differs(w, now)) {
                notes.signature = Some(report::SigChange { before: was.clone(), after: now.clone() });
                notes.flags.push(if outside > 0 {
                    report::Flag { level: "warn", text: format!("Signature changed, and {} outside this PR {} not updated", people(outside, "caller"), if outside == 1 { "was" } else { "were" }) }
                } else {
                    report::Flag { level: "note", text: "Signature changed".to_string() }
                });
            }
        }
        let callable = matches!(def.kind, lang::Kind::Function | lang::Kind::Method | lang::Kind::Class);
        if callable && outside > 0 && !tested.contains(&id) {
            let existing = test_refs.get(&id).copied().unwrap_or(0);
            notes.flags.push(if existing == 0 {
                report::Flag { level: "warn", text: "Used outside this PR, and no test appears to refer to it".to_string() }
            } else {
                report::Flag { level: "note", text: format!("No test changed with it ({} already {} to it)", people(existing, "test"), if existing == 1 { "refers" } else { "refer" }) }
            });
        }
        if notes.callers_total > 0 || notes.signature.is_some() || !notes.flags.is_empty() {
            callers.insert(id, notes);
        }
    }

    for (id, links) in std::mem::take(&mut removed_links) {
        callers.entry(id).or_default().removed_links = links;
    }

    lap("removed symbols");
    let mut flows = Vec::new();
    let mut isolated = Vec::new();
    let mut tests_used: HashSet<String> = HashSet::new();
    for comp in &comps {
        if comp.nodes.len() < 2 {
            isolated.extend(comp.nodes.iter().map(|&id| report::sym(&ws, &changes, &callers, id)));
            continue;
        }
        let nodes: HashSet<DefId> = comp.nodes.iter().copied().collect();
        let touching = report::tests_touching(&mut ws, &tests, &nodes);
        tests_used.extend(touching.iter().cloned());
        // Tests worth running: the changed ones above, and any other test that refers to a changed symbol.
        let targets: HashSet<DefId> = nodes.intersection(&changed).copied().collect();
        let mut run_tests = ws.tests_reaching(&targets);
        run_tests.extend(touching.iter().filter(|t| !run_tests.contains(t)).cloned().collect::<Vec<_>>());
        run_tests.sort();
        flows.push(report::flow(&ws, &changes, &callers, comp, &edges, touching, run_tests));
    }
    let alone: HashSet<DefId> = comps.iter().filter(|c| c.nodes.len() < 2).flat_map(|c| c.nodes.iter().copied()).filter(|id| changed.contains(id)).collect();
    let isolated_run_tests = ws.tests_reaching(&alone);
    lap("tests to run");
    // Most to check first; size breaks ties.
    flows.sort_by_key(|f| std::cmp::Reverse((f.risk, f.changed)));
    let mut test_syms: Vec<report::Sym> = tests
        .iter()
        .filter(|&&t| !tests_used.contains(ws.path(t)))
        .map(|&t| report::sym(&ws, &changes, &callers, t))
        .collect();
    test_syms.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    isolated.sort_by(|a, b| (std::cmp::Reverse(report::risk(a)), &a.file, a.line).cmp(&(std::cmp::Reverse(report::risk(b)), &b.file, b.line)));

    if cli.format != Format::Markdown {
        for f in &mut flows {
            report::attach_code(&mut ws, &added_lines, &removed_blocks, &moved_from, &mut f.symbols);
        }
        report::attach_code(&mut ws, &added_lines, &removed_blocks, &moved_from, &mut isolated);
        report::attach_code(&mut ws, &added_lines, &removed_blocks, &moved_from, &mut test_syms);
    }

    let resolution = match (ws.scip.is_some(), ws.used_names) {
        _ if ws.scip.as_ref().is_some_and(|i| i.is_exclusive()) => "editor",
        (true, false) => "scip",
        (true, true) => "scip+names",
        _ => "names",
    };
    let branch = match &cli.head {
        Some(h) => Some(h.strip_prefix("origin/").unwrap_or(h).to_string()),
        None => git::run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|b| b.trim().to_string()).filter(|b| b != "HEAD"),
    };
    let ticket = branch.as_deref().and_then(ticket_key).or_else(|| cli.ticket_from.as_deref().and_then(ticket_key)).map(|key| report::Ticket {
        url: cli.ticket_url.as_ref().map(|t| t.replace("{key}", &key)),
        key,
    });
    let mut unlinked: Vec<report::UnlinkedRequest> = ws
        .unlinked
        .clone()
        .into_iter()
        .filter(|u| changed.contains(&u.def))
        .map(|u| report::UnlinkedRequest {
            file: ws.path(u.def).to_string(),
            line: u.row + 1,
            method: u.method,
            path: u.path,
            reason: u.reason,
            symbol: graph::display_name(&ws, u.def),
        })
        .collect();
    unlinked.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    unlinked.dedup_by(|a, b| (&a.file, a.line, &a.method, &a.path) == (&b.file, b.line, &b.method, &b.path));
    let rep = Report {
        branch,
        ticket,
        root: root.to_string_lossy().into_owned(),
        editor: match cli.editor {
            Editor::Vscode => "vscode",
            Editor::Cursor => "cursor",
            Editor::None => "",
        }
        .to_string(),
        base,
        head: cli.head.clone().unwrap_or_else(|| "working tree".to_string()),
        resolution: resolution.to_string(),
        hops: cli.hops,
        order: if cli.order == Order::BottomUp { "bottom-up" } else { "top-down" },
        files_changed: diffs.len(),
        symbols_changed: changes.len(),
        flows,
        isolated,
        tests: test_syms,
        isolated_run_tests,
        test_lines: ws.test_lines.iter().map(|(p, l)| (p.clone(), *l)).collect(),
        deleted,
        unlinked_requests: unlinked,
        other_files: other,
        history,
    };

    lap("build report");
    let text = match cli.format {
        Format::Markdown => report::markdown(&rep),
        Format::Html => report::html(&rep),
        Format::Json => serde_json::to_string_pretty(&rep)? + "\n",
    };
    match &cli.output {
        Some(path) => std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?,
        None => print!("{text}"),
    }
    lap("render and write");
    if cli.timings {
        eprintln!("prflow: {:<28} {:>7.0} ms", "total", started.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(())
}

/// Changed files as they were at the base revision, keyed by their current path:
/// (path at the base, parsed file).
fn parse_base(root: &std::path::Path, from: &str, diffs: &[git::FileDiff]) -> HashMap<String, (String, lang::ParsedFile)> {
    let mut base = git::Source::new(root, Some(from));
    let mut out = HashMap::new();
    for d in diffs.iter().filter(|d| !d.binary && d.removed > 0) {
        let gone = d.status == git::Status::Deleted;
        let old_path = if gone { &d.path } else { d.old_path.as_ref().unwrap_or(&d.path) };
        let Some(language) = lang::Lang::from_path(old_path) else { continue };
        let Some(src) = base.read(old_path).filter(|s| s.len() < 1_000_000) else { continue };
        if let Some(old) = lang::parse(old_path, language, &src) {
            out.insert(d.path.clone(), (old_path.clone(), old));
        }
    }
    out
}

/// Symbols present at the base revision whose every line was removed and that have
/// no counterpart in the new version of the file.
fn find_deleted(
    ws: &mut Workspace,
    before: &HashMap<String, (String, lang::ParsedFile)>,
    diffs: &[git::FileDiff],
    changes: &HashMap<DefId, Change>,
) -> Vec<report::Deleted> {
    let mut out = Vec::new();
    for d in diffs {
        let Some((old_path, old)) = before.get(&d.path) else { continue };
        let gone = d.status == git::Status::Deleted;
        let language = old.lang;
        let removed: HashMap<usize, &String> = d.hunks.iter().flat_map(|h| (h.old_start..).zip(&h.removed)).collect();
        let new_file = if gone { None } else { ws.load(&d.path) };
        let mut covered_to = 0;
        for def in old.defs.iter().skip(1) {
            if matches!(def.kind, lang::Kind::Impl | lang::Kind::Namespace) || def.test || def.end_line <= covered_to {
                continue;
            }
            if !(def.start_line..=def.end_line).all(|l| removed.contains_key(&l)) {
                continue;
            }
            let same = |n: &lang::Def| n.name == def.name && n.container == def.container && n.kind == def.kind;
            if new_file.is_some_and(|nf| ws.files[nf as usize].defs.iter().any(same)) {
                continue;
            }
            covered_to = def.end_line;
            // Several new symbols can share the name; prefer one in the same directory.
            let dir = old_path.rsplit_once('/').map_or("", |(d, _)| d);
            let mut targets: Vec<String> = changes
                .iter()
                .filter(|(id, c)| c.new && same(ws.def(**id)))
                .map(|(id, _)| ws.path(*id).to_string())
                .collect();
            targets.sort_by_key(|p| (p.rsplit_once('/').map_or("", |(d, _)| d) != dir, p.clone()));
            let moved_to = targets.into_iter().next();
            let (mentions, total) = if moved_to.is_some() || resolve::is_test_path(old_path) || matches!(def.kind, lang::Kind::Style | lang::Kind::Key) {
                (Vec::new(), 0)
            } else {
                ws.mentions_of(&def.name, def.container.as_deref(), def.kind, language.family(), 5)
            };
            out.push(report::Deleted {
                name: match (&def.container, def.kind) {
                    (_, lang::Kind::Style) => format!(".{}", def.name),
                    (Some(c), _) => format!("{c}.{}", def.name),
                    _ => def.name.clone(),
                },
                kind: def.kind,
                file: old_path.clone(),
                line: def.start_line,
                end_line: def.end_line,
                moved_to,
                mentions: mentions.into_iter().map(|(file, line)| report::Location { file, line }).collect(),
                mentions_total: total,
                code: (def.start_line..=def.end_line).map(|l| removed[&l].clone()).collect(),
            });
        }
    }
    out
}

/// References the change deleted from a symbol to another, where both are still there. Only
/// claimed when the caller no longer mentions the name at all and the name resolves to one symbol.
/// A caller not otherwise counted as changed (its last line was deleted) is added to `changes`.
fn find_removed_links(
    ws: &mut Workspace,
    before: &HashMap<String, (String, lang::ParsedFile)>,
    diffs: &[git::FileDiff],
    changes: &mut HashMap<DefId, Change>,
) -> HashMap<DefId, Vec<report::RemovedLink>> {
    let same = |a: &lang::Def, b: &lang::Def| a.name == b.name && a.container == b.container && a.kind == b.kind;
    // Definitions that are no longer where they were: a name among them may now resolve to a namesake.
    let mut gone: Vec<&lang::Def> = Vec::new();
    for (path, (_, old)) in before {
        let now = ws.load(path);
        gone.extend(old.defs.iter().skip(1).filter(|o| !now.is_some_and(|f| ws.files[f as usize].defs.iter().any(|n| same(n, o)))));
    }
    let mut out: HashMap<DefId, Vec<report::RemovedLink>> = HashMap::new();
    for d in diffs.iter().filter(|d| d.status != git::Status::Deleted) {
        let Some((_, old)) = before.get(&d.path) else { continue };
        let Some(f) = ws.load(&d.path) else { continue };
        let removed: HashSet<usize> = d.hunks.iter().flat_map(|h| h.old_start..h.old_start + h.removed.len()).collect();
        let Some(source) = ws.read_lines(&d.path) else { continue };
        for r in old.refs.iter().filter(|r| r.def != 0 && removed.contains(&(r.row as usize + 1))) {
            let was = &old.defs[r.def];
            // The caller must be one definition before and one after.
            let now: Vec<usize> = (1..ws.files[f as usize].defs.len()).filter(|&i| same(&ws.files[f as usize].defs[i], was)).collect();
            let [def] = now.as_slice() else { continue };
            if old.defs.iter().filter(|o| same(o, was)).count() != 1 {
                continue;
            }
            let caller = &ws.files[f as usize].defs[*def];
            let (start, end) = (caller.start_line, caller.end_line.min(source.len()));
            if start == 0 || source[start - 1..end].iter().any(|l| mentions(l, &r.name)) {
                continue;
            }
            let Some(to) = ws.resolve_removed(f, *def, r, old) else { continue };
            let target = ws.def(to);
            // A new symbol can only have been called before if it is one that moved.
            let new = changes.get(&to).is_some_and(|c| c.new);
            let mut namesakes = gone.iter().filter(|g| g.name == target.name).peekable();
            let existed = if new { namesakes.peek().is_some() && namesakes.all(|g| same(g, target)) } else { namesakes.peek().is_none() };
            if !existed {
                continue;
            }
            let link = report::RemovedLink {
                name: graph::display_name(ws, to),
                file: ws.path(to).to_string(),
                line: target.start_line,
                was_line: r.row as usize + 1,
                call: r.call,
                to,
            };
            let id = (f, *def as u32);
            changes.entry(id).or_insert_with(|| {
                let lines = (was.start_line..=was.end_line).filter(|l| removed.contains(l)).count();
                Change { removed: lines, ..Default::default() }
            });
            let links = out.entry(id).or_default();
            if !links.iter().any(|l| l.to == to) {
                links.push(link);
            }
        }
    }
    out
}

/// Whether a line still says `name`, as a whole word.
fn mentions(line: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(at, _)| !line[..at].ends_with(word) && !line[at + name.len()..].starts_with(word))
}

#[derive(serde::Serialize)]
struct QueryPos {
    file: String,
    line: u32,
    col: u32,
}

#[derive(serde::Serialize)]
struct Queries {
    root: String,
    /// Identifiers to resolve to their definition.
    refs: Vec<QueryPos>,
    /// Symbol names to find all references of.
    defs: Vec<QueryPos>,
    /// Member calls among `refs`: also find the implementations of what they resolve to.
    impls: Vec<QueryPos>,
}

/// What an editor needs to answer for prflow to link this change exactly.
///
/// Only identifiers that could matter are listed: those named like a changed symbol,
/// or like an unchanged symbol that mentions a modified one (a possible link in between).
/// Each definition lists a name once per shape, not once per occurrence.
fn queries(ws: &Workspace, changes: &HashMap<DefId, Change>, root: &std::path::Path) -> Queries {
    let named = |id: &DefId| ws.def(*id).kind != lang::Kind::Module && !ws.is_test(*id);
    let mut wanted: HashSet<&str> = changes.keys().filter(|id| named(id)).map(|id| ws.def(*id).name.as_str()).collect();
    let modified: HashSet<&str> =
        changes.iter().filter(|(id, c)| !c.new && named(id)).map(|(id, _)| ws.def(*id).name.as_str()).collect();
    for file in ws.files.iter().filter(|f| !resolve::is_test_path(&f.path)) {
        for r in file.refs.iter().filter(|r| r.def != 0 && modified.contains(r.name.as_str())) {
            wanted.insert(file.defs[r.def].name.as_str());
        }
    }

    let mut ids: Vec<DefId> = changes.keys().copied().collect();
    ids.sort();
    let mut refs = Vec::new();
    let mut defs = Vec::new();
    let mut impls = Vec::new();
    for id in ids {
        let file = &ws.files[id.0 as usize];
        let mut seen: HashSet<(&str, bool, bool)> = HashSet::new();
        for r in file.refs.iter().filter(|r| r.def == id.1 as usize && wanted.contains(r.name.as_str())) {
            if seen.insert((r.name.as_str(), r.member, r.scoped)) {
                refs.push(QueryPos { file: file.path.clone(), line: r.row, col: r.cols[1] });
                if r.call && r.member && !r.self_recv {
                    impls.push(QueryPos { file: file.path.clone(), line: r.row, col: r.cols[1] });
                }
            }
        }
        if !changes[&id].new && named(&id) {
            if let Some((row, cols)) = ws.def(id).name_pos {
                defs.push(QueryPos { file: file.path.clone(), line: row, col: cols[1] });
            }
        }
    }
    Queries { root: root.to_string_lossy().into_owned(), refs, defs, impls }
}

/// First issue key in a branch name: capital letters, a dash, digits (ABC-123).
fn ticket_key(branch: &str) -> Option<String> {
    let bytes = branch.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_uppercase() || (i > start && bytes[i].is_ascii_digit())) {
            i += 1;
        }
        let letters = i - start;
        if letters >= 2 && bytes.get(i) == Some(&b'-') && (start == 0 || !bytes[start - 1].is_ascii_alphanumeric()) {
            let digits = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 0 {
                return Some(branch[start..i + 1 + digits].to_string());
            }
        }
        i = i.max(start + 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::ticket_key;

    #[test]
    fn finds_ticket_keys() {
        assert_eq!(ticket_key("feature/ABC-123-new-onboarding").as_deref(), Some("ABC-123"));
        assert_eq!(ticket_key("feature/ABC2-7").as_deref(), Some("ABC2-7"));
        assert_eq!(ticket_key("chore: ABC-456: skip ignored files").as_deref(), Some("ABC-456"));
        assert_eq!(ticket_key("fix-typo"), None);
        assert_eq!(ticket_key("release-2026-12"), None);
        assert_eq!(ticket_key("X-1"), None);
    }
}
