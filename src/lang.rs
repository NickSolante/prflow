//! Tree-sitter layer: turn a source file into definitions (symbols) and the
//! identifier references found inside each of them.

use serde::Serialize;
use std::collections::HashSet;
use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    TypeScript,
    Tsx,
    JavaScript,
    Rust,
    Python,
    Go,
    /// CSS, SCSS and Less: only class rules are read, for CSS-module links.
    Css,
}

impl Lang {
    pub fn from_path(path: &str) -> Option<Lang> {
        let file = path.rsplit('/').next()?;
        let (_, ext) = file.rsplit_once('.')?;
        Some(match ext {
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "rs" => Lang::Rust,
            "py" => Lang::Python,
            "go" => Lang::Go,
            "css" | "scss" | "sass" | "less" => Lang::Css,
            _ => return None,
        })
    }

    /// Languages that can reference each other's symbols.
    pub fn family(self) -> u8 {
        match self {
            // Stylesheets sit with the scripts that import them.
            Lang::TypeScript | Lang::Tsx | Lang::JavaScript | Lang::Css => 0,
            Lang::Rust => 1,
            Lang::Python => 2,
            Lang::Go => 3,
        }
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::Css => unreachable!("stylesheets are not parsed with tree-sitter"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Top-level code of a file that is not inside any other definition.
    Module,
    Function,
    Method,
    Class,
    Struct,
    Interface,
    Trait,
    Type,
    Enum,
    Const,
    Namespace,
    Impl,
    /// A CSS rule for one class.
    Style,
}

impl Kind {
    pub fn is_container(self) -> bool {
        matches!(self, Kind::Class | Kind::Trait | Kind::Namespace | Kind::Impl)
    }
    pub fn is_type_like(self) -> bool {
        matches!(
            self,
            Kind::Class | Kind::Struct | Kind::Interface | Kind::Trait | Kind::Type | Kind::Enum
        )
    }
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    /// Name of the enclosing class / impl target / namespace, if any.
    pub container: Option<String>,
    pub kind: Kind,
    pub start_byte: usize,
    pub end_byte: usize,
    /// 1-based, inclusive.
    pub start_line: usize,
    pub end_line: usize,
    /// 0-based row of the name token plus its column in bytes, UTF-16 units and code points.
    pub name_pos: Option<(u32, [u32; 3])>,
    /// Carries a test attribute such as `#[test]` or `#[cfg(test)]`.
    pub test: bool,
    /// Parameters and return type of a function or method, whitespace collapsed.
    pub signature: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CtxKind {
    If,
    Loop,
}

/// A control-flow block that encloses a call inside its definition.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub id: usize,
    pub start: usize,
    pub kind: CtxKind,
    pub label: String,
    /// 0 = then / loop body, 1 = else.
    pub branch: u8,
}

#[derive(Clone, Debug)]
pub struct Ref {
    pub name: String,
    /// Index into `ParsedFile::defs` of the definition this identifier sits in.
    pub def: usize,
    pub byte: usize,
    pub row: u32,
    pub cols: [u32; 3],
    pub call: bool,
    /// `x.name` style access.
    pub member: bool,
    /// `X::name` style access.
    pub scoped: bool,
    /// Receiver is this / self / Self.
    pub self_recv: bool,
    /// Receiver is a single plain identifier (`utils.name`, `pkg.Name`).
    pub recv_ident: bool,
    pub ctx: Vec<Ctx>,
}

pub struct ParsedFile {
    pub path: String,
    pub lang: Lang,
    /// `defs[0]` is always the Module pseudo-definition.
    pub defs: Vec<Def>,
    pub refs: Vec<Ref>,
    /// Every identifier in the file, imports included.
    pub idents: HashSet<String>,
    /// Text of all import statements, used to tell same-named symbols apart.
    pub imports: String,
    /// Top-level statements as (first line, last line, ignorable) — imports and comments are ignorable.
    pub top_spans: Vec<(usize, usize, bool)>,
    /// HTTP routes this file serves (NestJS-style decorators).
    pub routes: Vec<Route>,
    /// HTTP requests this file makes with a literal path.
    pub http_calls: Vec<HttpCall>,
    /// CSS-module imports as (local name, import source).
    pub css_imports: Vec<(String, String)>,
    /// Uses of a CSS-module class, such as `styles.tile`.
    pub css_refs: Vec<CssRef>,
    /// Handlers that wait on a named event, queue job or message: (definition, kind, name).
    pub listeners: Vec<(usize, &'static str, String)>,
    /// Places that emit a named event, add a queue job or send a message.
    pub emits: Vec<Emit>,
    /// Database tables this file's entities map to: (entity class, table).
    pub entities: Vec<(usize, String)>,
    /// Tables named in SQL strings of a migration file.
    pub sql_tables: Vec<SqlTable>,
}

#[derive(Clone, Debug)]
pub struct Emit {
    pub def: usize,
    /// "emit", "add" or "send": the method called.
    pub verb: &'static str,
    pub name: String,
    pub byte: usize,
    pub row: u32,
}

#[derive(Clone, Debug)]
pub struct SqlTable {
    pub def: usize,
    pub table: String,
    pub byte: usize,
    pub row: u32,
}

#[derive(Clone, Debug)]
pub struct Route {
    /// Handler method.
    pub def: usize,
    pub method: String,
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct HttpCall {
    pub def: usize,
    pub method: String,
    /// Path with `*` in place of each interpolated value.
    pub path: String,
    pub byte: usize,
    pub row: u32,
}

#[derive(Clone, Debug)]
pub struct CssRef {
    pub def: usize,
    /// Import source of the stylesheet, as written.
    pub source: String,
    pub class: String,
    pub byte: usize,
    pub row: u32,
}

impl ParsedFile {
    /// Innermost real definition covering a 1-based line, if any.
    pub fn def_at_line(&self, line: usize) -> Option<usize> {
        (1..self.defs.len())
            .rev()
            .find(|&i| self.defs[i].start_line <= line && line <= self.defs[i].end_line)
    }

    /// Innermost definition containing a byte offset, or 0 for top-level code.
    /// Definitions are in source order, so only those starting at or before it can match.
    fn def_at_byte(&self, byte: usize) -> usize {
        let upto = self.defs.partition_point(|d| d.start_byte <= byte);
        (1..upto).rev().find(|&i| byte < self.defs[i].end_byte).unwrap_or(0)
    }

    /// True when a changed line outside every definition is real top-level code.
    pub fn is_toplevel_code(&self, line: usize) -> bool {
        self.top_spans.iter().any(|&(s, e, ignorable)| s <= line && line <= e && !ignorable)
    }
}

pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

fn field<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.child_by_field_name(name)
}

fn is_field(parent: Node, name: &str, child: Node) -> bool {
    field(parent, name).is_some_and(|c| c.id() == child.id())
}

fn is_import_kind(kind: &str) -> bool {
    matches!(
        kind,
        "import_statement"
            | "import_declaration"
            | "import_from_statement"
            | "future_import_statement"
            | "use_declaration"
            | "extern_crate_declaration"
            | "package_clause"
    )
}

fn is_ident_kind(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "property_identifier"
            | "type_identifier"
            | "field_identifier"
            | "shorthand_property_identifier"
            | "private_property_identifier"
    )
}

fn is_function_value(n: Option<Node>) -> bool {
    n.is_some_and(|v| {
        matches!(
            v.kind(),
            "arrow_function" | "function_expression" | "function" | "generator_function"
        )
    })
}

/// Base type name of a Rust/Go type expression: `Foo<T>` -> `Foo`, `*Foo` -> `Foo`.
fn base_type_name(n: Node, src: &[u8]) -> String {
    match n.kind() {
        "type_identifier" | "identifier" => return text(n, src).to_string(),
        "generic_type" => {
            if let Some(t) = field(n, "type") {
                return base_type_name(t, src);
            }
        }
        "scoped_type_identifier" => {
            if let Some(t) = field(n, "name") {
                return text(t, src).to_string();
            }
        }
        _ => {}
    }
    let mut stack = vec![n];
    while let Some(c) = stack.pop() {
        if c.kind() == "type_identifier" {
            return text(c, src).to_string();
        }
        let mut w = c.walk();
        let kids: Vec<Node> = c.children(&mut w).collect();
        stack.extend(kids.into_iter().rev());
    }
    text(n, src).to_string()
}

struct Found<'a> {
    kind: Kind,
    name: String,
    name_node: Option<Node<'a>>,
    /// Override for the container name (Go receivers).
    container: Option<String>,
}

fn named<'a>(kind: Kind, n: Node<'a>, src: &[u8]) -> Option<Found<'a>> {
    let name_node = field(n, "name")?;
    Some(Found { kind, name: text(name_node, src).to_string(), name_node: Some(name_node), container: None })
}

fn classify<'a>(
    n: Node<'a>,
    lang: Lang,
    src: &[u8],
    parent: Option<Kind>,
    up: (Option<Node<'a>>, Option<Node<'a>>),
) -> Option<Found<'a>> {
    let in_type = matches!(parent, Some(Kind::Class | Kind::Impl | Kind::Trait));
    let fn_kind = if in_type { Kind::Method } else { Kind::Function };
    let k = n.kind();
    match lang {
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => match k {
            "function_declaration" | "generator_function_declaration" | "function_signature" => {
                named(Kind::Function, n, src)
            }
            "class_declaration" | "abstract_class_declaration" => named(Kind::Class, n, src),
            "interface_declaration" => named(Kind::Interface, n, src),
            "type_alias_declaration" => named(Kind::Type, n, src),
            "enum_declaration" => named(Kind::Enum, n, src),
            "internal_module" => named(Kind::Namespace, n, src),
            "method_definition" | "abstract_method_signature" => named(Kind::Method, n, src),
            "method_signature" if parent == Some(Kind::Class) => named(Kind::Method, n, src),
            "public_field_definition" | "field_definition" if is_function_value(field(n, "value")) => {
                let name_node = field(n, "name").or_else(|| field(n, "property"))?;
                Some(Found {
                    kind: Kind::Method,
                    name: text(name_node, src).to_string(),
                    name_node: Some(name_node),
                    container: None,
                })
            }
            "variable_declarator" => {
                let scope = up.1?;
                let module_scope = matches!(scope.kind(), "program" | "export_statement")
                    || (scope.kind() == "statement_block"
                        && scope.parent().is_some_and(|p| p.kind() == "internal_module"));
                let name_node = field(n, "name")?;
                if !module_scope || name_node.kind() != "identifier" {
                    return None;
                }
                let kind =
                    if is_function_value(field(n, "value")) { Kind::Function } else { Kind::Const };
                Some(Found {
                    kind,
                    name: text(name_node, src).to_string(),
                    name_node: Some(name_node),
                    container: None,
                })
            }
            _ => None,
        },
        Lang::Rust => match k {
            "function_item" | "function_signature_item" => named(fn_kind, n, src),
            "struct_item" | "union_item" => named(Kind::Struct, n, src),
            "enum_item" => named(Kind::Enum, n, src),
            "trait_item" => named(Kind::Trait, n, src),
            "impl_item" => {
                let t = field(n, "type")?;
                Some(Found { kind: Kind::Impl, name: base_type_name(t, src), name_node: None, container: None })
            }
            "mod_item" if field(n, "body").is_some() => named(Kind::Namespace, n, src),
            "const_item" | "static_item" => named(Kind::Const, n, src),
            "type_item" => named(Kind::Type, n, src),
            "macro_definition" => named(Kind::Function, n, src),
            _ => None,
        },
        Lang::Python => match k {
            "function_definition" => named(fn_kind, n, src),
            "class_definition" => named(Kind::Class, n, src),
            "assignment" => {
                if up.0?.kind() != "expression_statement" || up.1?.kind() != "module" {
                    return None;
                }
                let left = field(n, "left")?;
                if left.kind() != "identifier" {
                    return None;
                }
                Some(Found {
                    kind: Kind::Const,
                    name: text(left, src).to_string(),
                    name_node: Some(left),
                    container: None,
                })
            }
            _ => None,
        },
        Lang::Go => match k {
            "function_declaration" => named(Kind::Function, n, src),
            "method_declaration" => {
                let mut f = named(Kind::Method, n, src)?;
                f.container = field(n, "receiver").map(|r| base_type_name(r, src));
                Some(f)
            }
            "type_spec" | "type_alias" => {
                let is_iface = field(n, "type").is_some_and(|t| t.kind() == "interface_type");
                named(if is_iface { Kind::Interface } else { Kind::Struct }, n, src)
            }
            "const_spec" | "var_spec" => {
                // (parent, grandparent) is (declaration, file), or (spec list, declaration) for grouped vars.
                let top = if up.0?.kind() == "var_spec_list" { up.1?.parent()? } else { up.1? };
                if top.kind() != "source_file" {
                    return None;
                }
                named(Kind::Const, n, src)
            }
            _ => None,
        },
        Lang::Css => None,
    }
}

/// Widen a definition to the statement that carries it (export, decorators, doc comments).
fn outer_range(n: Node, src: &[u8]) -> (usize, usize, usize, usize, bool) {
    let mut test = false;
    let mut o = n;
    if matches!(
        n.kind(),
        "variable_declarator" | "type_spec" | "type_alias" | "const_spec" | "var_spec" | "assignment"
    ) {
        if let Some(p) = n.parent() {
            if p.named_child_count() == 1 {
                o = p;
            }
        }
    }
    while let Some(p) = o.parent() {
        if matches!(p.kind(), "export_statement" | "decorated_definition") {
            o = p;
        } else {
            break;
        }
    }
    let mut s = o;
    while let Some(prev) = s.prev_sibling() {
        let k = prev.kind();
        let attached = k == "decorator" || k == "attribute_item";
        let doc = k.contains("comment")
            && prev.end_position().row + 1 >= s.start_position().row
            && prev
                .prev_sibling()
                .is_none_or(|pp| pp.end_position().row < prev.start_position().row);
        if attached || doc {
            test |= k == "attribute_item" && text(prev, src).contains("test");
            s = prev;
        } else {
            break;
        }
    }
    (s.start_byte(), o.end_byte(), s.start_position().row + 1, o.end_position().row + 1, test)
}

fn position(n: Node, src: &[u8]) -> (u32, [u32; 3]) {
    let p = n.start_position();
    let line_start = n.start_byte().saturating_sub(p.column);
    let prefix = &src[line_start..n.start_byte()];
    let b = p.column as u32;
    if prefix.is_ascii() {
        return (p.row as u32, [b, b, b]);
    }
    let s = String::from_utf8_lossy(prefix);
    (p.row as u32, [b, s.encode_utf16().count() as u32, s.chars().count() as u32])
}

fn clean_label(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_end_matches('{').trim();
    let mut out: String = trimmed.chars().take(60).collect();
    if trimmed.chars().count() > 60 {
        out.push('…');
    }
    out
}

/// (is a call, member access, scoped access, receiver is self, receiver is a plain identifier)
///
/// `ancestors` is the path from the root down to the node's parent. It is passed in
/// because `Node::parent` re-walks the tree from the root on every call.
fn shape(n: Node, ancestors: &[Node], src: &[u8]) -> (bool, bool, bool, bool, bool) {
    let (mut member, mut scoped, mut self_recv, mut recv_ident) = (false, false, false, false);
    if let Some(&p) = ancestors.last() {
        let recv = match p.kind() {
            "member_expression" if is_field(p, "property", n) => {
                member = true;
                field(p, "object")
            }
            "field_expression" if is_field(p, "field", n) => {
                member = true;
                field(p, "value")
            }
            "attribute" if is_field(p, "attribute", n) => {
                member = true;
                field(p, "object")
            }
            "selector_expression" if is_field(p, "field", n) => {
                member = true;
                field(p, "operand")
            }
            "scoped_identifier" | "scoped_type_identifier" if is_field(p, "name", n) => {
                scoped = true;
                field(p, "path")
            }
            _ => None,
        };
        self_recv = recv.is_some_and(|r| matches!(text(r, src), "this" | "self" | "Self" | "super"));
        recv_ident = recv.is_some_and(|r| matches!(r.kind(), "identifier" | "package_identifier"));
    }
    let mut cur = n;
    let mut call = false;
    for &p in ancestors.iter().rev() {
        match p.kind() {
            "call_expression" | "call" => {
                call = is_field(p, "function", cur);
                break;
            }
            "new_expression" => {
                call = is_field(p, "constructor", cur);
                break;
            }
            "macro_invocation" => {
                call = is_field(p, "macro", cur);
                break;
            }
            "jsx_opening_element" | "jsx_self_closing_element" => {
                call = is_field(p, "name", cur);
                break;
            }
            "member_expression" if is_field(p, "property", cur) => cur = p,
            "field_expression" if is_field(p, "field", cur) => cur = p,
            "attribute" if is_field(p, "attribute", cur) => cur = p,
            "selector_expression" if is_field(p, "field", cur) => cur = p,
            "scoped_identifier" if is_field(p, "name", cur) => cur = p,
            "generic_function" if is_field(p, "function", cur) => cur = p,
            "non_null_expression" | "parenthesized_expression" | "instantiation_expression" => cur = p,
            _ => break,
        }
    }
    (call, member, scoped, self_recv, recv_ident)
}

fn control_ctx(n: Node, ancestors: &[Node], src: &[u8]) -> Vec<Ctx> {
    let mut out = Vec::new();
    let mut c = n;
    for &p in ancestors.iter().rev() {
        match p.kind() {
            "if_statement" | "if_expression" => {
                let label = field(p, "condition").map(|x| clean_label(text(x, src))).unwrap_or_default();
                let branch = if is_field(p, "consequence", c) {
                    Some(0)
                } else {
                    let mut w = p.walk();
                    p.children_by_field_name("alternative", &mut w)
                        .any(|a| a.id() == c.id())
                        .then_some(1)
                };
                if let Some(branch) = branch {
                    out.push(Ctx { id: p.id(), start: p.start_byte(), kind: CtxKind::If, label, branch });
                }
            }
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement"
            | "for_expression" | "while_expression" | "loop_expression" => {
                if let Some(body) = field(p, "body").filter(|b| b.id() == c.id()) {
                    let head = src.get(p.start_byte()..body.start_byte()).unwrap_or_default();
                    let label = clean_label(&String::from_utf8_lossy(head));
                    out.push(Ctx { id: p.id(), start: p.start_byte(), kind: CtxKind::Loop, label, branch: 0 });
                }
            }
            _ => {}
        }
        c = p;
    }
    out.reverse();
    out
}

/// Parameters and return type of a function-like node.
fn signature_of(n: Node, src: &[u8]) -> Option<String> {
    let f = match n.kind() {
        "variable_declarator" | "public_field_definition" | "field_definition" => field(n, "value")?,
        _ => n,
    };
    let params = field(f, "parameters").or_else(|| field(f, "parameter"))?;
    // One line, without the padding a multi-line parameter list leaves behind.
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(", )", ")").replace(" )", ")");
    let mut out = tidy(text(params, src));
    if let Some(ret) = field(f, "return_type").or_else(|| field(f, "result")) {
        let ret = tidy(text(ret, src));
        out.push_str(if ret.starts_with(':') { "" } else { " -> " });
        out.push_str(&ret);
    }
    Some(out)
}

/// True when two signatures differ in more than layout.
pub fn signature_differs(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().replace(",)", ")");
    norm(a) != norm(b)
}

/// Text of a string or template literal with `*` for each interpolation, if it is one.
fn literal_path(n: Node, src: &[u8]) -> Option<String> {
    let raw = text(n, src);
    match n.kind() {
        "string" => Some(raw.trim_matches(|c| c == '"' || c == '\'').to_string()),
        "template_string" => {
            let inner = raw.trim_matches('`');
            let mut out = String::new();
            let mut depth = 0usize;
            let mut chars = inner.chars().peekable();
            while let Some(c) = chars.next() {
                if depth == 0 && c == '$' && chars.peek() == Some(&'{') {
                    chars.next();
                    depth = 1;
                    out.push('*');
                } else if depth > 0 {
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                } else {
                    out.push(c);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

const HTTP_VERBS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// `client.post('/users', body)` or `fetch('/users', { method: 'POST' })` -> (method, path).
fn http_call(n: Node, src: &[u8]) -> Option<(String, String)> {
    let callee = field(n, "function")?;
    let args = field(n, "arguments")?;
    let first = args.named_child(0)?;
    let method = match callee.kind() {
        "member_expression" => {
            let verb = text(field(callee, "property")?, src);
            if !HTTP_VERBS.contains(&verb) {
                return None;
            }
            verb.to_uppercase()
        }
        "identifier" if text(callee, src) == "fetch" => {
            let options = args.named_child(1).map(|o| text(o, src)).unwrap_or("");
            let after = options.split("method").nth(1).unwrap_or("");
            let verb: String = after.chars().skip_while(|c| !c.is_ascii_alphabetic()).take_while(|c| c.is_ascii_alphabetic()).collect();
            if verb.is_empty() { "GET".to_string() } else { verb.to_uppercase() }
        }
        _ => return None,
    };
    let path = literal_path(first, src)?;
    // A request path, not a map key or a config name.
    (path.starts_with('/') || path.starts_with("http") || path.starts_with("*/")).then_some((method, path))
}

/// `@Get(':id')` -> ("Get", ":id"); `@Controller()` -> ("Controller", "").
fn decorator_call(n: Node, src: &[u8]) -> Option<(String, String)> {
    let call = n.named_child(0).filter(|c| c.kind() == "call_expression")?;
    let name = text(field(call, "function")?, src).to_string();
    let arg = field(call, "arguments").and_then(|a| a.named_child(0));
    let path = arg.and_then(|a| literal_path(a, src)).unwrap_or_default();
    Some((name, path))
}

/// `events.emit('user.created', x)`, `queue.add('send-email', x)`, `client.send('sum', x)` -> (verb, name).
/// Only a plain string name counts; it is matched to a listener with exactly that name.
fn emit_call(n: Node, src: &[u8]) -> Option<(&'static str, String)> {
    let callee = field(n, "function").filter(|c| c.kind() == "member_expression")?;
    let verb = match text(field(callee, "property")?, src) {
        "emit" | "emitAsync" => "emit",
        "add" => "add",
        "send" => "send",
        _ => return None,
    };
    let first = field(n, "arguments")?.named_child(0).filter(|a| a.kind() == "string")?;
    let name = literal_path(first, src)?;
    (!name.is_empty()).then_some((verb, name))
}

/// Table name an `@Entity(...)` decorator gives, or the class name in snake case when it gives none.
fn entity_table(decorator: Node, class_name: &str, src: &[u8]) -> String {
    let raw = text(decorator, src);
    let quoted = |s: &str| {
        let start = s.find(|c| c == '\'' || c == '"')?;
        let q = s.as_bytes()[start] as char;
        let rest = &s[start + 1..];
        Some(rest[..rest.find(q)?].to_string())
    };
    let named = match raw.find("name") {
        Some(at) if raw.contains('{') => quoted(&raw[at..]),
        _ if raw.contains('{') => None,
        _ => quoted(raw),
    };
    named.filter(|n| !n.is_empty()).unwrap_or_else(|| {
        let mut out = String::new();
        for (i, c) in class_name.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        }
        out
    })
}

/// Table names an SQL fragment refers to: the word after TABLE, INTO, UPDATE, FROM, JOIN or REFERENCES.
fn tables_in_sql(sql: &str) -> Vec<String> {
    let words: Vec<&str> = sql.split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',' || c == ';').filter(|w| !w.is_empty()).collect();
    let mut out: Vec<String> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if !matches!(w.to_ascii_uppercase().as_str(), "TABLE" | "INTO" | "UPDATE" | "FROM" | "JOIN" | "REFERENCES") {
            continue;
        }
        let next = words[i + 1..].iter().find(|n| !matches!(n.to_ascii_uppercase().as_str(), "IF" | "NOT" | "EXISTS" | "ONLY"));
        let Some(name) = next else { continue };
        let name = name.rsplit('.').next().unwrap_or(name).trim_matches(|c| c == '"' || c == '`' || c == '\'' || c == '[' || c == ']' || c == '\\');
        let ok = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.chars().all(|c| c.is_ascii_digit());
        if ok && !out.iter().any(|o| o.eq_ignore_ascii_case(name)) {
            out.push(name.to_lowercase());
        }
    }
    out
}

/// `import styles from './x.module.css'` -> ("styles", "./x.module.css").
fn css_import(n: Node, src: &[u8]) -> Option<(String, String)> {
    let source = text(field(n, "source")?, src).trim_matches(|c| c == '"' || c == '\'').to_string();
    let stylesheet = [".css", ".scss", ".sass", ".less"].iter().any(|e| source.ends_with(e));
    if !stylesheet {
        return None;
    }
    let clause = text(n, src).strip_prefix("import")?.split(" from ").next()?.trim();
    let local = clause.strip_prefix("* as ").unwrap_or(clause).trim();
    (!local.is_empty() && local.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$')).then(|| (local.to_string(), source))
}

/// Class rules of a stylesheet, found by brace matching. Each class a selector names
/// becomes a definition spanning its rule; nested rules (SCSS, media queries) are included.
fn parse_css(path: &str, src: &[u8]) -> ParsedFile {
    let text: Vec<u8> = {
        // Blank out comments, keeping newlines so line numbers hold.
        let mut t = src.to_vec();
        let mut i = 0;
        while i + 1 < t.len() {
            if t[i] == b'/' && t[i + 1] == b'*' {
                while i < t.len() && !(t[i] == b'*' && t.get(i + 1) == Some(&b'/')) {
                    if t[i] != b'\n' {
                        t[i] = b' ';
                    }
                    i += 1;
                }
                for j in i..(i + 2).min(t.len()) {
                    t[j] = b' ';
                }
            }
            i += 1;
        }
        t
    };
    let total_lines = text.iter().filter(|&&b| b == b'\n').count() + 1;
    let mut defs = vec![Def {
        name: basename(path).to_string(),
        container: None,
        kind: Kind::Module,
        start_byte: 0,
        end_byte: src.len(),
        start_line: 1,
        end_line: total_lines,
        name_pos: None,
        test: false,
        signature: None,
    }];
    let mut idents = HashSet::new();
    let mut open: Vec<Vec<usize>> = Vec::new();
    let (mut line, mut sel_start, mut sel_line) = (1usize, 0usize, 1usize);
    let mut sel_seen = false;
    for (i, &b) in text.iter().enumerate() {
        match b {
            b'\n' => line += 1,
            b'{' => {
                let selector = String::from_utf8_lossy(&text[sel_start..i]).into_owned();
                let mut made = Vec::new();
                if !selector.trim_start().starts_with('@') {
                    let bytes = selector.as_bytes();
                    let mut names: Vec<String> = Vec::new();
                    let mut k = 0;
                    while k < bytes.len() {
                        let starts = bytes[k] == b'.'
                            && bytes.get(k + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c == b'-')
                            && (k == 0 || !bytes[k - 1].is_ascii_alphanumeric());
                        if starts {
                            let end = (k + 1..bytes.len())
                                .find(|&e| !(bytes[e].is_ascii_alphanumeric() || bytes[e] == b'_' || bytes[e] == b'-'))
                                .unwrap_or(bytes.len());
                            let name = selector[k + 1..end].to_string();
                            if !names.contains(&name) {
                                names.push(name);
                            }
                            k = end;
                        } else {
                            k += 1;
                        }
                    }
                    for name in names {
                        idents.insert(name.clone());
                        defs.push(Def {
                            name,
                            container: None,
                            kind: Kind::Style,
                            start_byte: sel_start,
                            end_byte: src.len(),
                            start_line: sel_line,
                            end_line: total_lines,
                            name_pos: None,
                            test: false,
                            signature: None,
                        });
                        made.push(defs.len() - 1);
                    }
                }
                open.push(made);
                sel_start = i + 1;
                sel_seen = false;
            }
            b'}' => {
                for d in open.pop().unwrap_or_default() {
                    defs[d].end_byte = i + 1;
                    defs[d].end_line = line;
                }
                sel_start = i + 1;
                sel_seen = false;
            }
            b';' => {
                sel_start = i + 1;
                sel_seen = false;
            }
            c if !c.is_ascii_whitespace() && !sel_seen => {
                sel_seen = true;
                sel_start = i;
                sel_line = line;
            }
            _ => {}
        }
    }
    ParsedFile {
        path: path.to_string(),
        lang: Lang::Css,
        defs,
        refs: Vec::new(),
        idents,
        imports: String::new(),
        top_spans: vec![(1, total_lines, false)],
        routes: Vec::new(),
        http_calls: Vec::new(),
        css_imports: Vec::new(),
        css_refs: Vec::new(),
        listeners: Vec::new(),
        emits: Vec::new(),
        entities: Vec::new(),
        sql_tables: Vec::new(),
    }
}

pub fn parse(path: &str, lang: Lang, src: &[u8]) -> Option<ParsedFile> {
    if lang == Lang::Css {
        return Some(parse_css(path, src));
    }
    let mut parser = Parser::new();
    parser.set_language(&lang.grammar()).ok()?;
    let tree = parser.parse(src, None)?;
    let root = tree.root_node();

    let mut defs = vec![Def {
        name: basename(path).to_string(),
        container: None,
        kind: Kind::Module,
        start_byte: 0,
        end_byte: src.len(),
        start_line: 1,
        end_line: root.end_position().row + 1,
        name_pos: None,
        test: false,
        signature: None,
    }];

    // Pass 1: definitions. Containers are entered; functions are not, so closures
    // and locals belong to the function that holds them.
    type Up<'t> = (Option<Node<'t>>, Option<Node<'t>>);
    let mut stack: Vec<(Node, Option<usize>, Up)> = vec![(root, None, (None, None))];
    while let Some((n, parent, up)) = stack.pop() {
        let mut next_parent = parent;
        let mut descend = true;
        if let Some(found) = classify(n, lang, src, parent.map(|p| defs[p].kind), up) {
            let (start_byte, end_byte, start_line, end_line, test) = outer_range(n, src);
            let container = found.container.or_else(|| {
                parent.filter(|&p| defs[p].kind.is_container()).map(|p| match &defs[p].container {
                    Some(outer) if defs[p].kind == Kind::Namespace => format!("{outer}.{}", defs[p].name),
                    _ => defs[p].name.clone(),
                })
            });
            defs.push(Def {
                name: found.name,
                container,
                kind: found.kind,
                start_byte,
                end_byte,
                start_line,
                end_line,
                name_pos: found.name_node.map(|nn| position(nn, src)),
                test: test || parent.is_some_and(|p| defs[p].test),
                signature: matches!(found.kind, Kind::Function | Kind::Method).then(|| signature_of(n, src)).flatten(),
            });
            if found.kind.is_container() {
                next_parent = Some(defs.len() - 1);
            } else {
                descend = false;
            }
        }
        if descend {
            let mut w = n.walk();
            let kids: Vec<Node> = n.children(&mut w).collect();
            stack.extend(kids.into_iter().rev().map(|k| (k, next_parent, (Some(n), up.0))));
        }
    }

    debug_assert!(defs.windows(2).all(|w| w[0].start_byte <= w[1].start_byte));

    let mut top_spans = Vec::new();
    let mut w = root.walk();
    for child in root.children(&mut w) {
        let k = child.kind();
        let ignorable = is_import_kind(k) || k.contains("comment");
        top_spans.push((child.start_position().row + 1, child.end_position().row + 1, ignorable));
    }

    let mut file = ParsedFile { path: path.to_string(), lang, defs, refs: Vec::new(), idents: HashSet::new(), imports: String::new(), top_spans, routes: Vec::new(), http_calls: Vec::new(), css_imports: Vec::new(), css_refs: Vec::new(), listeners: Vec::new(), emits: Vec::new(), entities: Vec::new(), sql_tables: Vec::new() };

    // Pass 2: identifiers, each attributed to the innermost definition around it.
    let name_positions: HashSet<(u32, u32)> =
        file.defs.iter().filter_map(|d| d.name_pos.map(|(r, c)| (r, c[0]))).collect();
    // A cursor walk avoids allocating a child list per node; this pass visits every node.
    let web = lang.family() == 0;
    let migration = web && path.to_ascii_lowercase().contains("migration");
    let mut controllers: Vec<(usize, String)> = Vec::new();
    let mut handlers: Vec<(usize, String, String)> = Vec::new();
    let mut cursor = root.walk();
    let mut ancestors: Vec<Node> = Vec::new();
    let mut depth = 0usize;
    let mut import_depth: Option<usize> = None;
    'walk: loop {
        let n = cursor.node();
        let k = n.kind();
        if n.child_count() == 0 {
            if is_ident_kind(k) {
                let name = text(n, src);
                if !name.is_empty() {
                    if !file.idents.contains(name) {
                        file.idents.insert(name.to_string());
                    }
                    let (row, cols) = position(n, src);
                    if import_depth.is_none() && !name_positions.contains(&(row, cols[0])) {
                        let def = file.def_at_byte(n.start_byte());
                        let (call, member, scoped, self_recv, recv_ident) = shape(n, &ancestors, src);
                        if member && recv_ident && !file.css_imports.is_empty() {
                            let recv = ancestors.last().and_then(|p| field(*p, "object")).map(|o| text(o, src)).unwrap_or("");
                            if let Some((_, source)) = file.css_imports.iter().find(|(local, _)| local == recv) {
                                file.css_refs.push(CssRef { def, source: source.clone(), class: name.to_string(), byte: n.start_byte(), row });
                            }
                        }
                        let mut ctx = if call { control_ctx(n, &ancestors, src) } else { Vec::new() };
                        let def_start = file.defs[def].start_byte;
                        ctx.retain(|c| def == 0 || c.start >= def_start);
                        file.refs.push(Ref {
                            name: name.to_string(),
                            def,
                            byte: n.start_byte(),
                            row,
                            cols,
                            call,
                            member,
                            scoped,
                            self_recv,
                            recv_ident,
                            ctx,
                        });
                    }
                }
            }
        } else {
            if import_depth.is_none() && is_import_kind(k) {
                import_depth = Some(depth);
                file.imports.push_str(text(n, src));
                file.imports.push('\n');
                if web {
                    file.css_imports.extend(css_import(n, src));
                }
            }
            if web && k == "decorator" {
                if let Some((name, path)) = decorator_call(n, src) {
                    let def = file.def_at_byte(n.start_byte());
                    match name.as_str() {
                        "Controller" => controllers.push((def, path)),
                        "Get" | "Post" | "Put" | "Patch" | "Delete" => handlers.push((def, name.to_uppercase(), path)),
                        "OnEvent" if !path.is_empty() => file.listeners.push((def, "event", path)),
                        "Process" if !path.is_empty() => file.listeners.push((def, "job", path)),
                        "MessagePattern" | "EventPattern" if !path.is_empty() => file.listeners.push((def, "message", path)),
                        "Entity" => {
                            let table = entity_table(n, &file.defs[def].name, src);
                            file.entities.push((def, table));
                        }
                        _ => {}
                    }
                }
            } else if web && k == "call_expression" {
                let def = file.def_at_byte(n.start_byte());
                let row = n.start_position().row as u32;
                if let Some((method, path)) = http_call(n, src) {
                    file.http_calls.push(HttpCall { def, method, path, byte: n.start_byte(), row });
                } else if let Some((verb, name)) = emit_call(n, src) {
                    file.emits.push(Emit { def, verb, name, byte: n.start_byte(), row });
                }
            } else if migration && (k == "string" || k == "template_string") {
                let def = file.def_at_byte(n.start_byte());
                let row = n.start_position().row as u32;
                for table in tables_in_sql(text(n, src).trim_matches(|c| c == '`' || c == '"' || c == '\'')) {
                    file.sql_tables.push(SqlTable { def, table, byte: n.start_byte(), row });
                }
            }
            if cursor.goto_first_child() {
                ancestors.push(n);
                depth += 1;
                continue;
            }
        }
        loop {
            if import_depth == Some(depth) {
                import_depth = None;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
            ancestors.pop();
            depth -= 1;
        }
    }
    // A handler's full route is its controller's prefix plus its own path.
    for (def, method, path) in handlers {
        let owner = file.defs[def].container.clone();
        let prefix = controllers
            .iter()
            .find(|(c, _)| Some(&file.defs[*c].name) == owner.as_ref())
            .map(|(_, p)| p.as_str())
            .unwrap_or("");
        file.routes.push(Route { def, method, path: format!("{prefix}/{path}") });
    }
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(f: &ParsedFile) -> Vec<String> {
        f.defs
            .iter()
            .skip(1)
            .map(|d| match &d.container {
                Some(c) => format!("{c}.{}", d.name),
                None => d.name.clone(),
            })
            .collect()
    }

    #[test]
    fn typescript_defs_and_calls() {
        let src = br#"
import { Repo } from './repo';
@Injectable()
export class UsersService {
  constructor(private readonly repo: Repo) {}
  @Log()
  async create(dto: CreateDto) {
    if (dto.admin) {
      await this.audit(dto);
    }
    return this.repo.save(dto);
  }
  private audit = (dto: CreateDto) => { helper(dto); };
}
export const helper = (x: unknown) => x;
export const LIMIT = 5;
export interface CreateDto { admin: boolean }
"#;
        let f = parse("users.service.ts", Lang::TypeScript, src).unwrap();
        assert_eq!(
            names(&f),
            vec![
                "UsersService",
                "UsersService.constructor",
                "UsersService.create",
                "UsersService.audit",
                "helper",
                "LIMIT",
                "CreateDto"
            ]
        );
        let create = f.defs.iter().position(|d| d.name == "create").unwrap();
        // The decorator line belongs to the method.
        assert_eq!(f.defs[create].start_line, 6);
        let audit = f.refs.iter().find(|r| r.name == "audit" && r.def == create).unwrap();
        assert!(audit.call && audit.member && audit.self_recv);
        assert_eq!(audit.ctx.len(), 1);
        assert_eq!(audit.ctx[0].label, "(dto.admin)");
        let save = f.refs.iter().find(|r| r.name == "save").unwrap();
        assert!(save.call && !save.self_recv && save.ctx.is_empty());
        assert!(!f.refs.iter().any(|r| r.name == "Repo" && r.def == 0));
    }

    #[test]
    fn web_extras() {
        let src = br#"
import styles from './Card.module.css';
@Controller('users')
export class UsersController {
  @Post('bulk')
  createBulk(body: Dto[], dryRun: boolean): Result { return go(body); }
  @Get(':id')
  findOne(id: string) { return 1; }
}
export const Card = () => <div className={styles.tile}>{api.post(`/api/users/${id}/invite`, {})}</div>;
export async function load() { return fetch('/users/bulk', { method: 'POST' }); }
"#;
        let f = parse("x.tsx", Lang::Tsx, src).unwrap();
        let routes: Vec<_> = f.routes.iter().map(|r| format!("{} {}", r.method, r.path)).collect();
        assert_eq!(routes, vec!["POST users/bulk", "GET users/:id"]);
        let calls: Vec<_> = f.http_calls.iter().map(|c| format!("{} {}", c.method, c.path)).collect();
        assert_eq!(calls, vec!["POST /api/users/*/invite", "POST /users/bulk"]);
        assert_eq!(f.css_refs.len(), 1);
        assert_eq!((f.css_refs[0].class.as_str(), f.css_refs[0].source.as_str()), ("tile", "./Card.module.css"));
        let bulk = f.defs.iter().find(|d| d.name == "createBulk").unwrap();
        assert_eq!(bulk.signature.as_deref(), Some("(body: Dto[], dryRun: boolean): Result"));
        assert!(!signature_differs("(a: string,\n b: number,)", "(a: string, b: number)"));
        assert!(signature_differs("(a: string)", "(a: string, b = 1)"));

        let src = br#"
@Entity({ name: 'user_accounts' })
export class Account {}
@Entity()
export class AuditLogEntry {}
export class Listener {
  @OnEvent('user.created')
  welcome() {}
  @Process('send-email')
  run() { this.events.emit('user.created', 1); this.queue.add('send-email', {}); list.add(item); }
}
export class M1700000000000 {
  async up(q) { await q.query(`ALTER TABLE "user_accounts" ADD "x" int`); await q.query('INSERT INTO public.audit_log_entry (a) SELECT a FROM old_log'); }
}
"#;
        let f = parse("src/migrations/1700000000000-m.ts", Lang::TypeScript, src).unwrap();
        assert_eq!(f.entities.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), vec!["user_accounts", "audit_log_entry"]);
        assert_eq!(f.listeners.iter().map(|l| (l.1, l.2.as_str())).collect::<Vec<_>>(), vec![("event", "user.created"), ("job", "send-email")]);
        assert_eq!(f.emits.iter().map(|e| (e.verb, e.name.as_str())).collect::<Vec<_>>(), vec![("emit", "user.created"), ("add", "send-email")]);
        assert_eq!(f.sql_tables.iter().map(|t| t.table.as_str()).collect::<Vec<_>>(), vec!["user_accounts", "audit_log_entry", "old_log"]);

        let css = b"/* .ghost { } */\n.tile, .tileSmall:hover { color: red; }\n@media (min-width: 1px) {\n  .tile { margin: 0.5rem; }\n}\n";
        let c = parse("Card.module.css", Lang::Css, css).unwrap();
        let rules: Vec<_> = c.defs.iter().skip(1).map(|d| (d.name.as_str(), d.start_line, d.end_line)).collect();
        assert_eq!(rules, vec![("tile", 2, 2), ("tileSmall", 2, 2), ("tile", 4, 4)]);
    }

    #[test]
    fn rust_python_go_defs() {
        let rs = b"struct A; impl A { fn new() -> Self { helper(); A } }\nfn helper() {}\ntrait T { fn m(&self); }";
        let f = parse("a.rs", Lang::Rust, rs).unwrap();
        assert_eq!(names(&f), vec!["A", "A", "A.new", "helper", "T", "T.m"]);
        assert!(f.refs.iter().any(|r| r.name == "helper" && r.call));

        let py = b"X = 1\nclass C:\n    def m(self):\n        self.n()\n    def n(self):\n        pass\ndef top():\n    C().m()\n";
        let f = parse("a.py", Lang::Python, py).unwrap();
        assert_eq!(names(&f), vec!["X", "C", "C.m", "C.n", "top"]);
        assert!(f.refs.iter().any(|r| r.name == "n" && r.call && r.self_recv));

        let go = b"package p\ntype S struct{}\nfunc (s *S) Run() { helper() }\nfunc helper() {}\n";
        let f = parse("a.go", Lang::Go, go).unwrap();
        assert_eq!(names(&f), vec!["S", "S.Run", "helper"]);
    }
}
