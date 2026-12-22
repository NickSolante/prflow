//! Reference resolution: which definition does an identifier point at?
//!
//! Two strategies. With a SCIP index the answer is exact, because it comes from the
//! language's own compiler. Without one, names are matched heuristically.

use crate::git::Source;
use crate::lang::{self, Ctx, Kind, Lang, ParsedFile, Ref};
use crate::openapi;
use anyhow::{Context, Result};
use protobuf::Message;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// (file index, definition index within that file)
pub type DefId = (u32, u32);

#[derive(Clone, Debug)]
pub struct Edge {
    pub to: DefId,
    pub call: bool,
    pub byte: usize,
    /// 1-based line of the reference.
    pub line: usize,
    pub ctx: Vec<Ctx>,
    /// For a request matched to a route handler: "POST /users/:id".
    pub via: Option<String>,
}

const MAX_FILE_BYTES: usize = 1_000_000;

/// Methods every Java or C# object has.
const OBJECT_METHODS: [&str; 6] = ["toString", "equals", "hashCode", "ToString", "Equals", "GetHashCode"];

struct ScipDoc {
    /// (row, column) -> (symbol id, is definition)
    occ: HashMap<(u32, u32), (u32, bool)>,
    local_defs: HashMap<u32, (u32, u32)>,
}

/// A position as an editor reports it: 0-based line, UTF-16 column.
#[derive(Deserialize)]
pub struct Pos {
    pub file: String,
    pub line: u32,
    pub col: u32,
}

/// "The identifier at `at` is defined at `to`."
#[derive(Deserialize)]
pub struct DefLink {
    #[serde(flatten)]
    pub at: Pos,
    pub to_file: String,
    pub to_line: u32,
    pub to_col: u32,
}

/// "The symbol whose name is at `at` is referred to from each of `uses`."
#[derive(Deserialize)]
pub struct RefLink {
    #[serde(flatten)]
    pub at: Pos,
    pub uses: Vec<Pos>,
}

/// "The symbol defined at `at` is implemented at each of `impls`."
#[derive(Deserialize)]
pub struct ImplLink {
    #[serde(flatten)]
    pub at: Pos,
    pub impls: Vec<Pos>,
}

/// Reference answers supplied from outside, for example by an editor's language server.
#[derive(Deserialize, Default)]
pub struct Links {
    #[serde(default)]
    pub definitions: Vec<DefLink>,
    #[serde(default)]
    pub references: Vec<RefLink>,
    #[serde(default)]
    pub implementations: Vec<ImplLink>,
}

pub struct ScipIndex {
    /// True for supplied links: they are the only source of references, for every file.
    exclusive: bool,
    interner: HashMap<String, u32>,
    local: Vec<bool>,
    docs: HashMap<String, ScipDoc>,
    doc_paths: Vec<String>,
    /// global symbol id -> (doc index, row, column)
    defs: HashMap<u32, (u32, u32, u32)>,
    /// symbol id -> symbols that implement it
    impls: HashMap<u32, Vec<u32>>,
}

impl ScipIndex {
    pub fn load(files: &[PathBuf], repo_root: &Path, scip_root: Option<&str>) -> Result<ScipIndex> {
        let mut idx = ScipIndex {
            exclusive: false,
            interner: HashMap::new(),
            local: Vec::new(),
            docs: HashMap::new(),
            doc_paths: Vec::new(),
            defs: HashMap::new(),
            impls: HashMap::new(),
        };
        for file in files {
            let bytes = std::fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
            let index = scip::types::Index::parse_from_bytes(&bytes)
                .with_context(|| format!("{} is not a SCIP index", file.display()))?;
            // Paths in the index are relative to where the indexer ran. If that is a
            // subdirectory of this repository, prefix them; anywhere else (a temporary
            // worktree, a CI checkout) is taken to be the repository root.
            let prefix = match scip_root {
                Some(p) => p.trim_matches('/').to_string(),
                None => {
                    let project = index.metadata.project_root.trim_start_matches("file://");
                    Path::new(project)
                        .strip_prefix(repo_root)
                        .map(|p| p.to_string_lossy().trim_matches('/').to_string())
                        .ok()
                        // prflow's own indexing worktrees live under .git.
                        .filter(|p| !p.starts_with(".git"))
                        .unwrap_or_default()
                }
            };
            for doc in &index.documents {
                let rel = doc.relative_path.trim_start_matches("./");
                let path = if prefix.is_empty() { rel.to_string() } else { format!("{prefix}/{rel}") };
                let doc_id = idx.doc_paths.len() as u32;
                idx.doc_paths.push(path.clone());
                let mut sd = ScipDoc { occ: HashMap::new(), local_defs: HashMap::new() };
                for o in &doc.occurrences {
                    if o.symbol.is_empty() || o.range.len() < 3 {
                        continue;
                    }
                    let (row, col) = (o.range[0] as u32, o.range[1] as u32);
                    let next = idx.interner.len() as u32;
                    let sym = *idx.interner.entry(o.symbol.clone()).or_insert(next);
                    if sym == next {
                        idx.local.push(o.symbol.starts_with("local "));
                    }
                    let is_def = o.symbol_roles & 1 != 0;
                    sd.occ.insert((row, col), (sym, is_def));
                    if is_def {
                        if idx.local[sym as usize] {
                            sd.local_defs.insert(sym, (row, col));
                        } else {
                            idx.defs.entry(sym).or_insert((doc_id, row, col));
                        }
                    }
                }
                idx.docs.insert(path, sd);
                for info in &doc.symbols {
                    for rel in info.relationships.iter().filter(|r| r.is_implementation) {
                        let this = idx.intern(&info.symbol);
                        let iface = idx.intern(&rel.symbol);
                        let v = idx.impls.entry(iface).or_default();
                        if iface != this && !v.contains(&this) {
                            v.push(this);
                        }
                    }
                }
            }
        }
        Ok(idx)
    }

    /// Build the same lookup structure from supplied links instead of an index file.
    pub fn from_links(links: Links) -> ScipIndex {
        let mut idx = ScipIndex {
            exclusive: true,
            interner: HashMap::new(),
            local: Vec::new(),
            docs: HashMap::new(),
            doc_paths: Vec::new(),
            defs: HashMap::new(),
            impls: HashMap::new(),
        };
        let add = |idx: &mut ScipIndex, at: &Pos, to: (&str, u32, u32)| {
            for path in [at.file.as_str(), to.0] {
                if !idx.docs.contains_key(path) {
                    idx.doc_paths.push(path.to_string());
                    idx.docs.insert(path.to_string(), ScipDoc { occ: HashMap::new(), local_defs: HashMap::new() });
                }
            }
            let sym = idx.def_symbol(to.0, to.1, to.2);
            if (at.file.as_str(), at.line, at.col) != to {
                if let Some(doc) = idx.docs.get_mut(&at.file) {
                    doc.occ.insert((at.line, at.col), (sym, false));
                }
            }
        };
        for d in &links.definitions {
            add(&mut idx, &d.at, (&d.to_file, d.to_line, d.to_col));
        }
        for r in &links.references {
            for u in &r.uses {
                add(&mut idx, u, (&r.at.file, r.at.line, r.at.col));
            }
        }
        for il in &links.implementations {
            let key = idx.def_symbol(&il.at.file, il.at.line, il.at.col);
            for p in &il.impls {
                if (p.file.as_str(), p.line, p.col) == (il.at.file.as_str(), il.at.line, il.at.col) {
                    continue;
                }
                let imp = idx.def_symbol(&p.file, p.line, p.col);
                let v = idx.impls.entry(key).or_default();
                if !v.contains(&imp) {
                    v.push(imp);
                }
            }
        }
        idx
    }

    /// Symbol id for a string, interned; keeps `local` in step.
    fn intern(&mut self, name: &str) -> u32 {
        let next = self.interner.len() as u32;
        let sym = *self.interner.entry(name.to_string()).or_insert(next);
        if sym == next {
            self.local.push(name.starts_with("local "));
        }
        sym
    }

    /// Symbol for a definition position (supplied links), registering its document and location.
    fn def_symbol(&mut self, file: &str, line: u32, col: u32) -> u32 {
        if !self.docs.contains_key(file) {
            self.doc_paths.push(file.to_string());
            self.docs.insert(file.to_string(), ScipDoc { occ: HashMap::new(), local_defs: HashMap::new() });
        }
        let next = self.interner.len() as u32;
        let sym = *self.interner.entry(format!("{file}:{line}:{col}")).or_insert(next);
        if sym == next {
            self.local.push(false);
            let doc = self.doc_paths.iter().position(|p| p == file).unwrap_or(0) as u32;
            self.defs.insert(sym, (doc, line, col));
        }
        sym
    }

    pub fn is_exclusive(&self) -> bool {
        self.exclusive
    }

    pub fn covers(&self, path: &str) -> bool {
        self.exclusive || self.docs.contains_key(path)
    }

    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// Definition location (path, row, column) of a global symbol.
    fn loc(&self, sym: u32) -> Option<(String, u32, u32)> {
        let &(d, r, c) = self.defs.get(&sym)?;
        Some((self.doc_paths[d as usize].clone(), r, c))
    }

    /// Definition location (path, row, column) of the symbol referenced at a position,
    /// plus the locations of its implementations.
    fn target(&self, path: &str, row: u32, cols: [u32; 3]) -> Option<Target> {
        let doc = self.docs.get(path)?;
        // Column encoding differs between indexers: try UTF-16, bytes, then code points.
        let &(sym, is_def) = [cols[1], cols[0], cols[2]].iter().find_map(|&c| doc.occ.get(&(row, c)))?;
        if is_def {
            return None;
        }
        if self.local[sym as usize] {
            let &(r, c) = doc.local_defs.get(&sym)?;
            return Some(Target { primary: (path.to_string(), r, c), impls: Vec::new() });
        }
        let primary = self.loc(sym)?;
        let impls = self.impls.get(&sym).map(|v| v.iter().filter_map(|&i| self.loc(i)).collect()).unwrap_or_default();
        Some(Target { primary, impls })
    }
}

/// A resolved reference: where it is defined and where that is implemented.
struct Target {
    primary: (String, u32, u32),
    impls: Vec<(String, u32, u32)>,
}

/// Name a file is imported by: its stem, or its directory for index / mod / __init__ files.
fn module_name(path: &str) -> &str {
    let (dir, base) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    if matches!(stem, "index" | "mod" | "__init__" | "lib" | "main") && !dir.is_empty() {
        lang::basename(dir)
    } else {
        stem
    }
}

pub fn is_test_path(path: &str) -> bool {
    // Java and C# name test classes and test projects in mixed case.
    let (dirs, file) = path.rsplit_once('/').unwrap_or(("", path));
    if ["Test.java", "Tests.java", "Test.cs", "Tests.cs"].iter().any(|s| file.ends_with(s))
        || (file.ends_with(".cs") && dirs.split('/').any(|d| d.ends_with("Tests") || d.ends_with(".Test")))
    {
        return true;
    }
    let lower = path.to_ascii_lowercase();
    let base = lang::basename(&lower);
    [".spec.", ".test.", "_test.", ".e2e."].iter().any(|m| base.contains(m))
        || base.starts_with("test_")
        || ["test/", "tests/", "__tests__/", "e2e/"]
            .iter()
            .any(|d| lower.starts_with(d) || lower.contains(&format!("/{d}")))
}

/// Skips huge and minified files, which cost a lot and say little.
fn parseable(src: &[u8]) -> bool {
    let lines = src.iter().filter(|&&b| b == b'\n').count() + 1;
    src.len() <= MAX_FILE_BYTES && src.len() / lines <= 400
}

pub struct Workspace {
    pub files: Vec<ParsedFile>,
    /// For each test file listed to run, the first line where it refers to changed code.
    pub test_lines: HashMap<String, usize>,
    by_path: HashMap<String, Option<u32>>,
    source: Source,
    pub scip: Option<ScipIndex>,
    names: Option<HashMap<String, Vec<DefId>>>,
    /// Paths to seed the name index with when the whole repository is not scanned.
    pub seed: Vec<String>,
    pub scan_all: bool,
    edge_cache: HashMap<DefId, Rc<Vec<Edge>>>,
    /// True once any reference had to be resolved by name.
    pub used_names: bool,
    /// Definitions whose identifiers were looked up once per distinct name (see `representative`).
    pub sampled: HashSet<DefId>,
    /// Files parsed only for their routes: other languages than the change touches.
    route_only: HashSet<u32>,
    /// Every HTTP route in the repository: (handler, method, path segments).
    routes: Vec<(DefId, String, Vec<String>)>,
    /// Handlers waiting on a named event, job or message: (kind, name) -> handlers.
    listeners: HashMap<(&'static str, String), Vec<DefId>>,
    /// Entity classes by the table they map to.
    tables: HashMap<String, Vec<DefId>>,
    /// Requests that matched no single route, recorded as their definition's edges are computed.
    pub unlinked: Vec<UnlinkedRequest>,
}

/// An HTTP request that did not link to a route handler, and why.
#[derive(Clone)]
pub struct UnlinkedRequest {
    pub def: DefId,
    pub row: usize,
    pub method: String,
    pub path: String,
    pub reason: String,
}

/// Path segments with parameters and interpolations as `*`. Scheme, host and query are dropped.
fn segments(path: &str) -> Vec<String> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = path.split_once("://").map_or(path, |(_, rest)| rest.split_once('/').map_or("", |(_, p)| p));
    path.split('/')
        .filter(|s| !s.is_empty())
        .filter(|s| *s != "{$}")
        .map(|s| {
            // :id, {id}, {id:int}, <int:id>, [id], *rest, and a parameter inside a word.
            if s.starts_with(':') || s.contains(['*', '{', '<', '[']) { "*".to_string() } else { s.to_string() }
        })
        .collect()
}

/// Resolve `./x.module.css` against the importing file's directory.
fn join_path(from_file: &str, source: &str) -> Option<String> {
    if !source.starts_with('.') {
        return None;
    }
    let mut parts: Vec<&str> = from_file.split('/').collect();
    parts.pop();
    for seg in source.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// With supplied links, each definition is queried once per distinct (name, shape)
/// rather than once per occurrence. This is the occurrence that stands for the rest.
pub fn representative<'a>(file: &'a ParsedFile, r: &Ref) -> &'a Ref {
    file.refs
        .iter()
        .find(|o| o.def == r.def && o.name == r.name && o.member == r.member && o.scoped == r.scoped)
        .unwrap_or(&file.refs[0])
}

impl Workspace {
    pub fn new(source: Source, scip: Option<ScipIndex>) -> Workspace {
        Workspace {
            files: Vec::new(),
            test_lines: HashMap::new(),
            by_path: HashMap::new(),
            source,
            scip,
            names: None,
            seed: Vec::new(),
            scan_all: false,
            edge_cache: HashMap::new(),
            unlinked: Vec::new(),
            used_names: false,
            sampled: HashSet::new(),
            route_only: HashSet::new(),
            routes: Vec::new(),
            listeners: HashMap::new(),
            tables: HashMap::new(),
        }
    }

    /// Parse a file on first use. None for unsupported, missing, huge or minified files.
    pub fn load(&mut self, path: &str) -> Option<u32> {
        if let Some(&cached) = self.by_path.get(path) {
            return cached;
        }
        let parsed = Lang::from_path(path).and_then(|lang| {
            let src = self.source.read(path)?;
            if !parseable(&src) {
                return None;
            }
            lang::parse(path, lang, &src)
        });
        let id = parsed.map(|p| {
            self.files.push(p);
            (self.files.len() - 1) as u32
        });
        self.by_path.insert(path.to_string(), id);
        id
    }

    /// Lines of a file from the analysed revision.
    pub fn read_lines(&mut self, path: &str) -> Option<Vec<String>> {
        let bytes = self.source.read(path)?;
        Some(String::from_utf8_lossy(&bytes).lines().map(str::to_string).collect())
    }

    pub fn def(&self, id: DefId) -> &lang::Def {
        &self.files[id.0 as usize].defs[id.1 as usize]
    }

    pub fn path(&self, id: DefId) -> &str {
        &self.files[id.0 as usize].path
    }

    pub fn is_test(&self, id: DefId) -> bool {
        let file = &self.files[id.0 as usize];
        is_test_path(&file.path) || self.def(id).test
    }

    fn ensure_names(&mut self) {
        if self.names.is_some() {
            return;
        }
        let paths =
            if self.scan_all { self.source.list_files().unwrap_or_default() } else { self.seed.clone() };
        // Only languages the change touches can link to it.
        let families: HashSet<u8> = self.seed.iter().filter_map(|p| Lang::from_path(p)).map(Lang::family).collect();
        // Read file contents one by one (git serves them from a single process), then parse on all cores.
        // A request in the change can reach a route written in any language, so those files are
        // read for routes alone, and only when they look like they declare one.
        let has_requests = self
            .seed
            .iter()
            .filter_map(|p| self.by_path.get(p).copied().flatten())
            .any(|i| self.files[i as usize].http_calls.iter().any(|c| !c.path.is_empty()));
        // A checked-in OpenAPI spec names routes with their full paths; its handlers may be in any language.
        let spec_ops = if has_requests { self.spec_operations() } else { Vec::new() };
        let needles: Vec<&str> = spec_ops.iter().filter_map(|o| o.operation_id.as_deref()).flat_map(openapi::needles).collect();
        let mut pending = Vec::new();
        for p in paths {
            let Some(lang) = Lang::from_path(&p) else { continue };
            // Nothing refers to a YAML key by name, so other YAML files are never needed.
            if lang == Lang::Yaml || self.by_path.contains_key(&p) {
                continue;
            }
            let foreign = !families.is_empty() && !families.contains(&lang.family());
            let routes_ok = !foreign || (has_requests && matches!(lang, Lang::Rust | Lang::Python | Lang::Go | Lang::Java | Lang::CSharp));
            if foreign && !routes_ok && needles.is_empty() {
                continue;
            }
            let src = self.source.read(&p);
            let mut routes_ok = routes_ok;
            let mut keep = false;
            if foreign {
                routes_ok = routes_ok && src.as_deref().is_some_and(lang::may_declare_routes);
                keep = !needles.is_empty()
                    && src.as_deref().is_some_and(|s| {
                        let text = String::from_utf8_lossy(s);
                        needles.iter().any(|n| text.contains(n))
                    });
                if !routes_ok && !keep {
                    continue;
                }
            }
            pending.push((p, lang, src, foreign, routes_ok, keep));
        }
        let parsed: Vec<(String, Option<ParsedFile>, bool, bool)> = pending
            .into_par_iter()
            .map(|(p, lang, src, foreign, routes_ok, keep)| {
                let mut file = src.filter(|s| parseable(s)).and_then(|s| lang::parse(&p, lang, &s));
                // Read for the spec's handlers alone: its own routes are not wanted.
                if !routes_ok && let Some(f) = file.as_mut() {
                    f.routes.clear();
                }
                (p, file, foreign, keep)
            })
            .collect();
        for (p, file, foreign, keep) in parsed {
            if foreign && !keep && file.as_ref().is_none_or(|f| f.routes.is_empty()) {
                continue;
            }
            let id = file.map(|f| {
                self.files.push(f);
                (self.files.len() - 1) as u32
            });
            if foreign {
                self.route_only.extend(id);
            }
            self.by_path.insert(p, id);
        }
        let mut names: HashMap<String, Vec<DefId>> = HashMap::new();
        for (fi, file) in self.files.iter().enumerate() {
            if self.route_only.contains(&(fi as u32)) {
                continue;
            }
            for (di, d) in file.defs.iter().enumerate().skip(1) {
                if !matches!(d.kind, Kind::Impl | Kind::Style | Kind::Key) {
                    names.entry(d.name.clone()).or_default().push((fi as u32, di as u32));
                }
            }
        }
        self.names = Some(names);
        self.routes = self.collect_routes();
        self.add_spec_routes(&spec_ops);
        self.listeners.clear();
        self.tables.clear();
        for (fi, f) in self.files.iter().enumerate() {
            for (def, kind, name) in &f.listeners {
                self.listeners.entry((*kind, name.clone())).or_default().push((fi as u32, *def as u32));
            }
            for (def, table) in &f.entities {
                self.tables.entry(table.to_lowercase()).or_default().push((fi as u32, *def as u32));
            }
        }
    }

    /// Operations of the OpenAPI or Swagger specs among the repository's files, in the analysed revision.
    fn spec_operations(&mut self) -> Vec<openapi::Operation> {
        let mut out = Vec::new();
        for p in self.source.list_files().unwrap_or_default() {
            if !openapi::is_spec_path(&p) {
                continue;
            }
            let Some(bytes) = self.source.read(&p) else { continue };
            if bytes.len() > 8 * 1024 * 1024 {
                continue;
            }
            out.extend(openapi::parse(&p, &String::from_utf8_lossy(&bytes)).unwrap_or_default());
        }
        out
    }

    /// A spec operation whose handler is found (see `openapi::pick`) becomes a route with its full
    /// path. It replaces the code route of the same handler and method, since the spec knows the
    /// real prefix. An operation whose handler is missing or ambiguous adds nothing.
    fn add_spec_routes(&mut self, ops: &[openapi::Operation]) {
        if ops.is_empty() {
            return;
        }
        let mut defs: Vec<(&str, Option<&str>, DefId)> = Vec::new();
        for (fi, f) in self.files.iter().enumerate() {
            // UI components are never handlers.
            if f.lang == Lang::Tsx || f.path.ends_with(".jsx") {
                continue;
            }
            for (di, d) in f.defs.iter().enumerate().skip(1) {
                let id = (fi as u32, di as u32);
                // A function that sends a request is a client (often generated and named after the
                // operationId), not the handler that serves it.
                let client = f.http_calls.iter().any(|c| c.def == di);
                if matches!(d.kind, Kind::Function | Kind::Method) && !self.is_test(id) && !client {
                    defs.push((d.name.as_str(), d.container.as_deref(), id));
                }
            }
        }
        let mut found: Vec<(DefId, String, Vec<String>)> = Vec::new();
        for op in ops {
            let Some(handler) = op.operation_id.as_deref().and_then(|id| openapi::pick(id, &defs)) else { continue };
            let route = (handler, op.method.clone(), segments(&op.path));
            if !found.contains(&route) {
                found.push(route);
            }
        }
        self.routes.retain(|(h, m, _)| !found.iter().any(|(fh, fm, _)| fh == h && fm == m));
        self.routes.extend(found);
    }

    /// Every route with the definition it links to. A handler passed by name resolves to the one
    /// function or method of that name: in the same file, else in a file the route's file imports,
    /// else anywhere in the language. Otherwise the route links to the code that registers it.
    fn collect_routes(&self) -> Vec<(DefId, String, Vec<String>)> {
        let bare = |h: &'_ str| h.rsplit('.').next().unwrap_or_default().to_string();
        let wanted: HashSet<String> = self.files.iter().flat_map(|f| f.routes.iter()).filter_map(|r| r.handler.as_deref()).map(bare).collect();
        let mut by_name: HashMap<&str, Vec<DefId>> = HashMap::new();
        if !wanted.is_empty() {
            for (fi, f) in self.files.iter().enumerate() {
                for (di, d) in f.defs.iter().enumerate().skip(1) {
                    if matches!(d.kind, Kind::Function | Kind::Method) && wanted.contains(d.name.as_str()) {
                        by_name.entry(d.name.as_str()).or_default().push((fi as u32, di as u32));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (fi, f) in self.files.iter().enumerate() {
            for r in &f.routes {
                let mut target = (fi as u32, r.def as u32);
                if let Some(h) = r.handler.as_deref() {
                    // A named handler that can't be pinned to one definition links nowhere:
                    // pointing at the registering function (often `main`) would be a wrong link.
                    // C# writes `Type.Method`: only that type's method will do.
                    let (owner, h) = h.rsplit_once('.').map_or((None, h), |(o, m)| (Some(o), m));
                    let Some(cands) = by_name.get(h) else { continue };
                    let same_lang: Vec<DefId> = cands
                        .iter()
                        .copied()
                        .filter(|c| self.files[c.0 as usize].lang.family() == f.lang.family())
                        .filter(|&c| owner.is_none_or(|o| self.def(c).container.as_deref() == Some(o)))
                        .collect();
                    let local: Vec<DefId> = same_lang.iter().copied().filter(|c| c.0 == fi as u32).collect();
                    let imported: Vec<DefId> =
                        same_lang.iter().copied().filter(|c| c.0 != fi as u32 && f.imports.contains(module_name(self.path(*c)))).collect();
                    let pool = if !local.is_empty() {
                        local
                    } else if !imported.is_empty() {
                        imported
                    } else {
                        same_lang
                    };
                    let [only] = pool.as_slice() else { continue };
                    target = *only;
                }
                out.push((target, r.method.clone(), segments(&r.path)));
            }
        }
        out
    }

    /// The definition a reference points at, then up to six implementations of it.
    fn resolve_scip(&mut self, f: u32, r: &Ref) -> Vec<DefId> {
        let Some(scip) = self.scip.as_ref() else { return Vec::new() };
        let file = &self.files[f as usize];
        let found = scip.target(&file.path, r.row, r.cols).or_else(|| {
            if !self.sampled.contains(&(f, r.def as u32)) {
                return None;
            }
            let rep = representative(file, r);
            scip.target(&file.path, rep.row, rep.cols)
        });
        let Some(t) = found else { return Vec::new() };
        let mut out = Vec::new();
        let mut locs = vec![t.primary];
        // Only a call runs an implementation; a type mention of the interface stays on the interface.
        if r.call {
            locs.extend(t.impls.into_iter().take(6));
        }
        for (n, (path, row, col)) in locs.into_iter().enumerate() {
            let Some(tf) = self.load(&path) else {
                if n == 0 {
                    return Vec::new();
                }
                continue;
            };
            let file = &self.files[tf as usize];
            let exact = file
                .defs
                .iter()
                .position(|d| d.name_pos.is_some_and(|(drow, dcols)| drow == row && dcols.contains(&col)));
            match exact.or_else(|| file.def_at_line(row as usize + 1)) {
                Some(i) if !out.contains(&(tf, i as u32)) => out.push((tf, i as u32)),
                Some(_) => {}
                None if n == 0 => return Vec::new(),
                None => {}
            }
        }
        out
    }

    fn resolve_name(&mut self, f: u32, r: &Ref) -> Vec<DefId> {
        if r.name.len() < 2 || (!r.call && r.member) {
            return Vec::new();
        }
        self.ensure_names();
        self.used_names = true;
        let Some(cands) = self.names.as_ref().and_then(|n| n.get(&r.name)) else {
            return Vec::new();
        };
        let file = &self.files[f as usize];
        let owner = &file.defs[r.def];
        let mut out: Vec<DefId> = cands
            .iter()
            .copied()
            .filter(|&(cf, ci)| {
                let cfile = &self.files[cf as usize];
                let d = &cfile.defs[ci as usize];
                if cfile.lang.family() != file.lang.family() || (cf, ci as usize) == (f, r.def) {
                    return false;
                }
                let kind_ok = if r.call {
                    match d.kind {
                        Kind::Function => !r.member || (r.recv_ident && !r.self_recv),
                        Kind::Class | Kind::Struct => !r.member,
                        Kind::Method => r.member || r.scoped,
                        _ => false,
                    }
                } else {
                    d.kind.is_type_like() || matches!(d.kind, Kind::Const | Kind::Function | Kind::Block)
                };
                if !kind_ok {
                    return false;
                }
                if cf == f {
                    return true;
                }
                // A method in another file only counts if this file mentions its owner type.
                match (&d.container, d.kind) {
                    (Some(c), Kind::Method) => {
                        file.idents.contains(c.rsplit('.').next().unwrap_or(c))
                    }
                    _ => true,
                }
            })
            .collect();
        if matches!(file.lang, Lang::Java | Lang::CSharp) {
            self.narrow_typed(f, r, &mut out);
        }
        // A Terraform name is local to its folder, the module it is in.
        if file.lang == Lang::Terraform {
            let dir = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
            let here = dir(&file.path);
            out.retain(|&id| dir(self.path(id)) == here);
        }
        if r.self_recv {
            if let Some(oc) = &owner.container {
                let same: Vec<DefId> = out
                    .iter()
                    .copied()
                    .filter(|&id| id.0 == f && self.def(id).container.as_ref() == Some(oc))
                    .collect();
                if !same.is_empty() {
                    out = same;
                }
            }
        } else if !r.member && out.iter().any(|c| c.0 == f) {
            out.retain(|c| c.0 == f);
        }
        if out.len() > 1 {
            // Same name in several places: keep the ones this file imports from.
            let imported: Vec<DefId> = out
                .iter()
                .copied()
                .filter(|&id| {
                    let module = module_name(self.path(id));
                    id.0 != f
                        && match file.lang {
                            // Java imports end in the class name; C# `using` names a namespace, not a file.
                            Lang::Java => file.imports.contains(&format!(".{module};")),
                            Lang::CSharp => false,
                            _ => file.imports.contains(module),
                        }
                })
                .collect();
            if !imported.is_empty() {
                out = imported;
            }
        }
        // Still ambiguous: a missing link is better than a wrong one.
        if out.len() > 1 {
            out.clear();
        }
        out
    }

    /// What a reference the change removed pointed at, among the symbols of the analysed revision:
    /// `r` from `old`, resolved as if it were still inside definition `def` of file `f`. Matched by
    /// name under the usual rules, since an index of the head knows nothing of removed code.
    pub fn resolve_removed(&mut self, f: u32, def: usize, r: &Ref, old: &ParsedFile) -> Option<DefId> {
        let mut r = r.clone();
        r.def = def;
        // The file's mentions and imports as they were, which is what made the reference resolve.
        let file = &mut self.files[f as usize];
        let now = (std::mem::replace(&mut file.idents, old.idents.clone()), std::mem::replace(&mut file.imports, old.imports.clone()));
        let used_names = self.used_names;
        let found = self.resolve_name(f, &r);
        self.used_names = used_names;
        let file = &mut self.files[f as usize];
        (file.idents, file.imports) = now;
        let &to = found.first()?;
        // A mere mention could be a local of the same name, so it must be in this file or imported.
        (r.call || to.0 == f || old.imports.contains(module_name(self.path(to)))).then_some(to)
    }

    /// `name` and every type whose members it can use unqualified.
    fn related(&self, family: u8, name: &str) -> HashSet<String> {
        let mut out: HashSet<String> = HashSet::from([name.to_string()]);
        loop {
            let more: Vec<String> = self
                .files
                .iter()
                .filter(|f| f.lang.family() == family)
                .flat_map(|f| f.supers.iter())
                .filter(|(sub, sup)| out.contains(sub) && !out.contains(sup))
                .map(|(_, sup)| sup.clone())
                .collect();
            if more.is_empty() {
                return out;
            }
            out.extend(more);
        }
    }

    /// Java and C# say which type a member belongs to more often than a bare name does, so
    /// drop the candidates that the reference cannot mean.
    fn narrow_typed(&self, f: u32, r: &Ref, out: &mut Vec<DefId>) {
        if out.is_empty() {
            return;
        }
        let file = &self.files[f as usize];
        let owner = &file.defs[r.def];
        // The type the reference is written in.
        let here = if owner.kind.is_type_like() { Some(owner.name.as_str()) } else { owner.container.as_deref() };
        let qualifier = r.qualifier.as_deref();
        let parent = matches!(qualifier, Some("super" | "base"));
        let static_type = qualifier.filter(|q| q.starts_with(char::is_uppercase) || matches!(*q, "string" | "int"));
        let inherited = |c: &str| {
            file.imports.lines().any(|l| {
                (l.starts_with("import static ") || l.contains("using static ")) && l.split(['.', ';', ' ']).any(|part| part == c)
            })
        };
        let family = file.lang.family();
        let scope = (r.self_recv && r.call).then(|| here.map(|h| self.related(family, h))).flatten().unwrap_or_default();
        let named = static_type.map(|q| self.related(family, q)).unwrap_or_default();
        // A call to the caller's own name may be recursion or another overload: not knowable.
        let sibling = owner.kind == Kind::Method
            && owner.name == r.name
            && file.defs.iter().enumerate().any(|(i, d)| i != r.def && d.name == owner.name && d.container == owner.container);
        if r.self_recv && !parent && sibling {
            out.clear();
            return;
        }
        out.retain(|&id| {
            let d = self.def(id);
            let Some(c) = d.container.as_deref() else {
                // `Color.Red` is a member of `Color`, never a top-level type called `Red`.
                return !(r.scoped && !r.call && qualifier.is_some());
            };
            match d.kind {
                Kind::Method if parent => Some(c) != here && scope.contains(c),
                Kind::Method if r.self_recv => scope.contains(c) || inherited(c),
                Kind::Method => match static_type {
                    Some(_) => named.contains(c),
                    // `repo.save()` inside a class with its own `save` means the other one, and
                    // every object has `toString`, so its receiver's type is anyone's guess.
                    None => !(id.0 == f && Some(c) == here) && !OBJECT_METHODS.contains(&r.name.as_str()),
                },
                _ if r.scoped && qualifier.is_some() => qualifier == Some(c),
                Kind::Const => id.0 == f || inherited(c),
                _ => true,
            }
        });
    }

    /// Parse every supported file so that reverse lookups see the whole repository.
    pub fn ensure_all(&mut self) {
        if !self.scan_all || self.names.is_none() {
            self.scan_all = true;
            self.names = None;
            self.ensure_names();
        }
    }

    /// Definitions outside `exclude` that refer to `target`: (caller, line, is call).
    /// Returns at most `cap` of them plus the total found.
    /// The third value counts test code that refers to it, which is not listed.
    /// Test files with code that refers directly to any of `targets`, changed in this PR or not.
    pub fn tests_reaching(&mut self, targets: &HashSet<DefId>) -> Vec<String> {
        let mut by_name: HashMap<String, Vec<DefId>> = HashMap::new();
        for &t in targets {
            if self.def(t).kind != Kind::Module {
                by_name.entry(self.def(t).name.clone()).or_default().push(t);
            }
        }
        let mut candidates: Vec<DefId> = Vec::new();
        for (fi, file) in self.files.iter().enumerate() {
            if !by_name.keys().any(|n| file.idents.contains(n)) {
                continue;
            }
            let whole_file = is_test_path(&file.path);
            for r in file.refs.iter().filter(|r| by_name.contains_key(&r.name)) {
                let id = (fi as u32, r.def as u32);
                if (whole_file || file.defs[r.def].test) && !targets.contains(&id) && !candidates.contains(&id) {
                    candidates.push(id);
                }
            }
        }
        let mut out: Vec<String> = Vec::new();
        for c in candidates.into_iter().take(600) {
            let path = self.path(c).to_string();
            let first = self.edges_from(c).iter().filter(|e| targets.contains(&e.to)).map(|e| e.line).min();
            if let Some(line) = first {
                self.note_test_line(&path, line);
                if !out.contains(&path) {
                    out.push(path);
                }
            }
        }
        out.sort();
        out
    }

    /// Remember the earliest line of a test file that refers to changed code.
    pub fn note_test_line(&mut self, path: &str, line: usize) {
        let at = self.test_lines.entry(path.to_string()).or_insert(line);
        *at = (*at).min(line);
    }

    pub fn callers_of(&mut self, target: DefId, exclude: &HashSet<DefId>, cap: usize) -> (Vec<(DefId, usize, bool)>, usize, usize) {
        let name = self.def(target).name.clone();
        let family = self.files[target.0 as usize].lang.family();
        let mut candidates: Vec<DefId> = Vec::new();
        for (fi, file) in self.files.iter().enumerate() {
            if file.lang.family() != family || !file.idents.contains(&name) {
                continue;
            }
            for r in file.refs.iter().filter(|r| r.name == name) {
                let id = (fi as u32, r.def as u32);
                // An impl block mentioning its own type is not a caller.
                let wrapper = file.defs[r.def].kind == Kind::Impl;
                if id != target && !wrapper && !exclude.contains(&id) && candidates.last() != Some(&id) && !candidates.contains(&id) {
                    candidates.push(id);
                }
            }
        }
        let mut found = Vec::new();
        let mut tests = 0;
        for c in candidates.into_iter().take(400) {
            let Some(e) = self.edges_from(c).iter().find(|e| e.to == target).cloned() else { continue };
            if self.is_test(c) {
                tests += 1;
            } else {
                found.push((c, e.line, e.call));
            }
        }
        let total = found.len();
        found.truncate(cap);
        (found, total, tests)
    }

    /// Places that still mention a removed symbol, by name: (path, line). Empty when
    /// another definition with the same name exists, since the mentions are probably its.
    pub fn mentions_of(&self, name: &str, container: Option<&str>, kind: Kind, family: u8, cap: usize) -> (Vec<(String, usize)>, usize) {
        let same_name = self.names.as_ref().and_then(|n| n.get(name)).is_some_and(|defs| {
            defs.iter().any(|&id| {
                let d = self.def(id);
                self.files[id.0 as usize].lang.family() == family
                    && (kind != Kind::Method || (d.kind == Kind::Method && d.container.as_deref() == container))
            })
        });
        if same_name || name.len() < 3 {
            return (Vec::new(), 0);
        }
        let owner = container.map(|c| c.rsplit('.').next().unwrap_or(c));
        let mut out = Vec::new();
        for file in self.files.iter().filter(|f| f.lang.family() == family) {
            if !file.idents.contains(name) || owner.is_some_and(|o| kind == Kind::Method && !file.idents.contains(o)) {
                continue;
            }
            for r in file.refs.iter().filter(|r| r.name == name) {
                let ok = match kind {
                    // A constructor is used where its type is created.
                    Kind::Method if owner == Some(name) => r.call && !r.member,
                    Kind::Method => r.call && (r.member || r.scoped),
                    // A property is read through any object.
                    Kind::Property => true,
                    _ => !r.member,
                };
                if ok {
                    out.push((file.path.clone(), r.row as usize + 1));
                }
            }
        }
        out.dedup();
        let total = out.len();
        out.truncate(cap);
        (out, total)
    }

    /// Definitions referenced from inside `id`, in source order.
    pub fn edges_from(&mut self, id: DefId) -> Rc<Vec<Edge>> {
        if let Some(e) = self.edge_cache.get(&id) {
            return e.clone();
        }
        let file = &self.files[id.0 as usize];
        let refs: Vec<Ref> = file.refs.iter().filter(|r| r.def == id.1 as usize).cloned().collect();
        let covered = self.scip.as_ref().is_some_and(|s| s.covers(&file.path));
        let mut edges = Vec::new();
        for r in refs {
            let targets: Vec<DefId> = if covered { self.resolve_scip(id.0, &r) } else { self.resolve_name(id.0, &r) };
            let primary = targets.first().copied();
            for (n, &to) in targets.iter().enumerate() {
                if to == id {
                    continue;
                }
                let via = match primary {
                    Some(p) if covered && n > 0 => {
                        let d = self.def(p);
                        Some(match &d.container {
                            Some(c) => format!("through {c}.{}", d.name),
                            None => format!("through {}", d.name),
                        })
                    }
                    _ => None,
                };
                edges.push(Edge { to, call: r.call, byte: r.byte, line: r.row as usize + 1, ctx: r.ctx.clone(), via });
            }
        }
        // A request whose method and path match a route in this repository calls its handler.
        // The request path may carry a prefix (/api, a host), so routes match on its tail.
        let calls: Vec<lang::HttpCall> =
            self.files[id.0 as usize].http_calls.iter().filter(|c| c.def == id.1 as usize).cloned().collect();
        for c in calls {
            let want = segments(&c.path);
            let mut best: Vec<(usize, DefId, String)> = Vec::new();
            for (handler, method, route) in &self.routes {
                if (*method != c.method && method != "*") || route.is_empty() || route.len() > want.len() {
                    continue;
                }
                let tail = &want[want.len() - route.len()..];
                // ASP.NET matches paths in any case.
                let any_case = self.files[handler.0 as usize].lang == Lang::CSharp;
                let same = |r: &String, w: &String| r == w || (any_case && r.eq_ignore_ascii_case(w));
                let fits = route.iter().zip(tail).all(|(r, w)| r == "*" || w == "*" || same(r, w));
                let literal = route.iter().zip(tail).filter(|(r, w)| *r != "*" && same(r, w)).count();
                if fits && literal > 0 {
                    // A route as long as the request, matching all of it, beats any route matching its tail.
                    let exact = if route.len() == want.len() { 1 << 20 } else { 0 };
                    best.push((exact + literal * 2 + route.len(), *handler, format!("{} /{}", c.method, route.join("/").replace('*', ":param"))));
                }
            }
            let top = best.iter().map(|b| b.0).max().unwrap_or(0);
            best.retain(|b| b.0 == top);
            // Several routes of one handler (GET and POST on one path, stacked decorators) are not a tie.
            let mut seen = HashSet::new();
            best.retain(|b| seen.insert(b.1));
            let reason = if c.path.is_empty() {
                Some("URL built at runtime".to_string())
            } else {
                match best.as_slice() {
                    [] => Some("no matching route".to_string()),
                    [(_, handler, label)] => {
                        if *handler != id {
                            edges.push(Edge { to: *handler, call: true, byte: c.byte, line: c.row as usize + 1, ctx: Vec::new(), via: Some(label.clone()) });
                        }
                        None
                    }
                    many => Some(format!("{} routes match equally", many.len())),
                }
            };
            if let Some(reason) = reason {
                self.unlinked.push(UnlinkedRequest { def: id, row: c.row as usize, method: c.method.clone(), path: c.path.clone(), reason });
            }
        }
        // Emitting a named event, adding a named job or sending a named message reaches every
        // handler registered under exactly that name.
        let emits: Vec<lang::Emit> = self.files[id.0 as usize].emits.iter().filter(|e| e.def == id.1 as usize).cloned().collect();
        for e in emits {
            let kinds: &[&'static str] = match e.verb {
                "emit" => &["event", "message"],
                "add" => &["job"],
                _ => &["message"],
            };
            for kind in kinds {
                let handlers = self.listeners.get(&(*kind, e.name.clone())).cloned().unwrap_or_default();
                for to in handlers.into_iter().take(6).filter(|to| *to != id) {
                    edges.push(Edge { to, call: true, byte: e.byte, line: e.row as usize + 1, ctx: Vec::new(), via: Some(format!("{kind} {}", e.name)) });
                }
            }
        }
        // A migration that names a table touches the entity mapped to it.
        let sql: Vec<lang::SqlTable> = self.files[id.0 as usize].sql_tables.iter().filter(|t| t.def == id.1 as usize).cloned().collect();
        for t in sql {
            let entities = self.tables.get(&t.table).cloned().unwrap_or_default();
            if let [to] = entities.as_slice() {
                edges.push(Edge { to: *to, call: false, byte: t.byte, line: t.row as usize + 1, ctx: Vec::new(), via: Some(format!("table {}", t.table)) });
            }
        }
        // `styles.tile` uses the `.tile` rules of the stylesheet imported as `styles`.
        let css: Vec<lang::CssRef> =
            self.files[id.0 as usize].css_refs.iter().filter(|c| c.def == id.1 as usize).cloned().collect();
        for c in css {
            let Some(sheet) = join_path(&self.files[id.0 as usize].path, &c.source).and_then(|p| self.load(&p)) else { continue };
            let rules: Vec<u32> = self.files[sheet as usize]
                .defs
                .iter()
                .enumerate()
                .filter(|(_, d)| d.kind == Kind::Style && d.name == c.class)
                .map(|(i, _)| i as u32)
                .collect();
            for rule in rules {
                edges.push(Edge { to: (sheet, rule), call: false, byte: c.byte, line: c.row as usize + 1, ctx: Vec::new(), via: None });
            }
        }
        edges.sort_by_key(|e| e.byte);
        let rc = Rc::new(edges);
        self.edge_cache.insert(id, rc.clone());
        rc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scip::types::{Document, Index, Occurrence, Relationship, SymbolInformation};

    fn pos(file: &str, line: u32, col: u32) -> Pos {
        Pos { file: file.into(), line, col }
    }

    #[test]
    fn links_report_implementations() {
        let links = Links {
            definitions: vec![DefLink { at: pos("a.ts", 3, 4), to_file: "i.ts".into(), to_line: 1, to_col: 2 }],
            references: vec![],
            implementations: vec![ImplLink { at: pos("i.ts", 1, 2), impls: vec![pos("c.ts", 5, 6), pos("i.ts", 1, 2)] }],
        };
        let idx = ScipIndex::from_links(links);
        let t = idx.target("a.ts", 3, [4, 4, 4]).unwrap();
        assert_eq!(t.primary, ("i.ts".to_string(), 1, 2));
        assert_eq!(t.impls, vec![("c.ts".to_string(), 5, 6)]);
    }

    fn occ(sym: &str, row: i32, col: i32, role: i32) -> Occurrence {
        Occurrence { range: vec![row, col, col + 3], symbol: sym.into(), symbol_roles: role, ..Default::default() }
    }

    #[test]
    fn scip_relationships_report_implementations() {
        let mut iface = Document { relative_path: "i.ts".into(), ..Default::default() };
        iface.occurrences.push(occ("pkg I#run().", 1, 2, 1));
        let mut imp = Document { relative_path: "c.ts".into(), ..Default::default() };
        imp.occurrences.push(occ("pkg C#run().", 5, 6, 1));
        imp.symbols.push(SymbolInformation {
            symbol: "pkg C#run().".into(),
            relationships: vec![Relationship { symbol: "pkg I#run().".into(), is_implementation: true, ..Default::default() }],
            ..Default::default()
        });
        let mut user = Document { relative_path: "a.ts".into(), ..Default::default() };
        user.occurrences.push(occ("pkg I#run().", 3, 4, 0));
        let index = Index { documents: vec![iface, imp, user], ..Default::default() };
        let path = std::env::temp_dir().join(format!("prflow-impl-test-{}.scip", std::process::id()));
        std::fs::write(&path, index.write_to_bytes().unwrap()).unwrap();
        let idx = ScipIndex::load(&[path.clone()], Path::new("/nonexistent"), None).unwrap();
        std::fs::remove_file(&path).ok();
        let t = idx.target("a.ts", 3, [4, 4, 4]).unwrap();
        assert_eq!(t.primary, ("i.ts".to_string(), 1, 2));
        assert_eq!(t.impls, vec![("c.ts".to_string(), 5, 6)]);
    }
}
