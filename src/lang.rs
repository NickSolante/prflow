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
    Java,
    CSharp,
    /// CSS, SCSS and Less: only class rules are read, for CSS-module links.
    Css,
    /// Only its keys are read, so a change can name the part of the config it is in.
    Yaml,
    /// Terraform's top-level blocks, and the references between them.
    Terraform,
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
            "java" => Lang::Java,
            "cs" => Lang::CSharp,
            "css" | "scss" | "sass" | "less" => Lang::Css,
            // A lockfile's keys are package versions, not anything a reviewer reads.
            "yaml" | "yml" if file != "pnpm-lock.yaml" => Lang::Yaml,
            "tf" | "tfvars" => Lang::Terraform,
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
            Lang::Yaml => 4,
            Lang::Terraform => 5,
            Lang::Java => 6,
            Lang::CSharp => 7,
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
            Lang::Java => tree_sitter_java::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Lang::Terraform => tree_sitter_hcl::LANGUAGE.into(),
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
    /// A YAML key in a document's top two levels.
    Key,
    /// A Terraform block, named as Terraform refers to it.
    Block,
    /// A C# property.
    Property,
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
    /// Java and C#: the receiver's name (`repo`, `Math`, `super`), used to tell types apart.
    pub qualifier: Option<String>,
    pub ctx: Vec<Ctx>,
}

pub struct ParsedFile {
    pub path: String,
    pub lang: Lang,
    /// `defs[0]` is always the Module pseudo-definition.
    pub defs: Vec<Def>,
    pub refs: Vec<Ref>,
    /// Java and C#: (type, type whose members it can use unqualified): base types and outer classes.
    pub supers: Vec<(String, String)>,
    /// Every identifier in the file, imports included.
    pub idents: HashSet<String>,
    /// Text of all import statements, used to tell same-named symbols apart.
    pub imports: String,
    /// Top-level statements as (first line, last line, ignorable) — imports and comments are ignorable.
    pub top_spans: Vec<(usize, usize, bool)>,
    /// HTTP routes this file serves: decorators, registration calls, or its place in the tree.
    pub routes: Vec<Route>,
    /// HTTP requests this file makes. An empty path is a URL built at runtime, which never links.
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
    /// Definition the route is declared in: the handler method, or the code that registers it.
    pub def: usize,
    /// Upper-case verb, or `*` for any method.
    pub method: String,
    pub path: String,
    /// Last name of a handler that is passed by name (`listUsers`, `controller.list`).
    pub handler: Option<String>,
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

/// Lines (1-based) that are part of a string spanning several lines, where whitespace is data.
pub fn multiline_string_lines(lang: Lang, src: &[u8]) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut parser = Parser::new();
    if parser.set_language(&lang.grammar()).is_err() {
        return out;
    }
    let Some(tree) = parser.parse(src, None) else { return out };
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        let (first, last) = (n.start_position().row, n.end_position().row);
        if first == last {
            continue;
        }
        if ["string", "heredoc", "block_scalar", "template_literal"].iter().any(|k| n.kind().contains(k)) {
            out.extend(first + 1..=last + 1);
        }
        let mut cursor = n.walk();
        stack.extend(n.children(&mut cursor));
    }
    out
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
            | "package_declaration"
            | "using_directive"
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
        Lang::Java => match k {
            "class_declaration" | "record_declaration" => named(Kind::Class, n, src),
            "interface_declaration" | "annotation_type_declaration" => named(Kind::Interface, n, src),
            "enum_declaration" => named(Kind::Enum, n, src),
            "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => named(Kind::Method, n, src),
            "variable_declarator" => {
                // Only constants: interface fields, and `static final` fields.
                let decl = up.0?;
                let constant = decl.kind() == "constant_declaration"
                    || (decl.kind() == "field_declaration" && {
                        let mut w = decl.walk();
                        decl.children(&mut w).any(|c| {
                            c.kind() == "modifiers" && {
                                let words: Vec<&str> = text(c, src).split_whitespace().collect();
                                words.contains(&"static") && words.contains(&"final")
                            }
                        })
                    });
                constant.then(|| named(Kind::Const, n, src)).flatten()
            }
            _ => None,
        },
        Lang::CSharp => match k {
            "class_declaration" | "record_declaration" => named(Kind::Class, n, src),
            "struct_declaration" => named(Kind::Struct, n, src),
            "interface_declaration" => named(Kind::Interface, n, src),
            "enum_declaration" => named(Kind::Enum, n, src),
            "delegate_declaration" => named(Kind::Type, n, src),
            "method_declaration" | "constructor_declaration" => named(Kind::Method, n, src),
            "property_declaration" => named(Kind::Property, n, src),
            "variable_declarator" => {
                let decl = up.1?;
                if decl.kind() != "field_declaration" {
                    return None;
                }
                let mut w = decl.walk();
                let words: Vec<&str> = decl.children(&mut w).filter(|c| c.kind() == "modifier").map(|c| text(c, src)).collect();
                let constant = words.contains(&"const") || (words.contains(&"static") && words.contains(&"readonly"));
                constant.then(|| named(Kind::Const, n, src)).flatten()
            }
            _ => None,
        },
        Lang::Css | Lang::Yaml | Lang::Terraform => None,
    }
}

/// Names of the types a Java or C# type declaration extends or implements.
fn super_types(n: Node, src: &[u8]) -> Vec<String> {
    fn name_of(t: Node, src: &[u8]) -> Option<String> {
        match t.kind() {
            "type_identifier" | "identifier" => Some(text(t, src).to_string()),
            "generic_type" | "generic_name" => t.named_child(0).and_then(|c| name_of(c, src)),
            "qualified_name" => field(t, "name").and_then(|c| name_of(c, src)),
            "scoped_type_identifier" => t.named_child(t.named_child_count().saturating_sub(1) as u32).and_then(|c| name_of(c, src)),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut w = n.walk();
    for clause in n.named_children(&mut w) {
        if !matches!(clause.kind(), "superclass" | "super_interfaces" | "extends_interfaces" | "base_list") {
            continue;
        }
        let mut cw = clause.walk();
        for t in clause.named_children(&mut cw) {
            if t.kind() == "type_list" {
                let mut tw = t.walk();
                out.extend(t.named_children(&mut tw).filter_map(|x| name_of(x, src)));
            } else {
                out.extend(name_of(t, src));
            }
        }
    }
    out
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
    // A Java or C# field with one name covers its whole declaration, modifiers and annotations included.
    if n.kind() == "variable_declarator" {
        let mut p = n.parent();
        if p.is_some_and(|p| p.kind() == "variable_declaration") {
            p = p.and_then(|p| p.parent());
        }
        if let Some(p) = p.filter(|p| matches!(p.kind(), "field_declaration" | "constant_declaration")) {
            let list = if n.parent() == Some(p) { p } else { n.parent().unwrap_or(p) };
            let mut w = list.walk();
            if list.named_children(&mut w).filter(|c| c.kind() == "variable_declarator").count() == 1 {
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
    // C#: `Foo<int>` sits where the plain name `Foo` would.
    let (name, above) = match ancestors.split_last() {
        Some((&g, rest)) if g.kind() == "generic_name" => (g, rest),
        _ => (n, ancestors),
    };
    if let Some(&p) = above.last() {
        let n = name;
        let recv = match p.kind() {
            "method_invocation" if is_field(p, "name", n) => {
                member = true;
                // No receiver means this class, one it extends, or one around it.
                self_recv = field(p, "object").is_none();
                field(p, "object")
            }
            "invocation_expression" if is_field(p, "function", n) => {
                member = true;
                self_recv = true;
                None
            }
            "field_access" if is_field(p, "field", n) => {
                member = true;
                field(p, "object")
            }
            "member_access_expression" if is_field(p, "name", n) => {
                member = true;
                field(p, "expression")
            }
            "member_binding_expression" if is_field(p, "name", n) => {
                member = true;
                None
            }
            "qualified_name" if is_field(p, "name", n) => {
                scoped = true;
                field(p, "qualifier")
            }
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
        self_recv |= recv.is_some_and(|r| matches!(text(r, src), "this" | "self" | "Self" | "super" | "base"));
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
            "method_invocation" => {
                call = is_field(p, "name", cur);
                break;
            }
            "invocation_expression" => {
                call = is_field(p, "function", cur);
                break;
            }
            "object_creation_expression" => {
                call = is_field(p, "type", cur);
                break;
            }
            "member_access_expression" | "member_binding_expression" | "qualified_name" if is_field(p, "name", cur) => cur = p,
            "generic_name" => cur = p,
            // Java: `new Box<String>()`.
            "generic_type" if p.named_child(0) == Some(cur) && p.parent().is_some_and(|g| g.kind() == "object_creation_expression") => cur = p,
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

/// Java and C#: the name of what a member is reached through, when it is a plain name or
/// ends in a type name (`repo`, `super`, `java.util.Objects`).
fn qualifier(n: Node, ancestors: &[Node], src: &[u8]) -> Option<String> {
    let (n, p) = match ancestors {
        [.., p, g] if g.kind() == "generic_name" => (*g, *p),
        [.., p] => (n, *p),
        [] => return None,
    };
    let recv = match p.kind() {
        "method_invocation" if is_field(p, "name", n) => field(p, "object"),
        "field_access" if is_field(p, "field", n) => field(p, "object"),
        "member_access_expression" if is_field(p, "name", n) => field(p, "expression"),
        _ => None,
    }?;
    match recv.kind() {
        "identifier" | "predefined_type" | "super" | "base" => Some(text(recv, src).to_string()),
        "generic_name" => recv.named_child(0).map(|c| text(c, src).to_string()),
        "field_access" | "member_access_expression" => field(recv, "field")
            .or_else(|| field(recv, "name"))
            .map(|c| text(c, src).to_string())
            .filter(|s| s.starts_with(char::is_uppercase)),
        _ => None,
    }
}

/// The name a C# `namespace A.B` declares, which refers to nothing.
fn in_namespace_name(ancestors: &[Node]) -> bool {
    ancestors
        .iter()
        .rev()
        .find(|a| a.kind() != "qualified_name")
        .is_some_and(|a| matches!(a.kind(), "namespace_declaration" | "file_scoped_namespace_declaration"))
}

/// Records the line span of each top-level statement. C# namespaces only wrap them, so their
/// contents count as top level.
fn top_level(n: Node, out: &mut Vec<(usize, usize, bool)>) {
    let mut w = n.walk();
    for child in n.children(&mut w) {
        let k = child.kind();
        match k {
            "namespace_declaration" => {
                if let Some(body) = field(child, "body") {
                    top_level(body, out);
                }
            }
            "file_scoped_namespace_declaration" => top_level(child, out),
            // Braces, semicolons and the namespace's own name are not code.
            _ if matches!(n.kind(), "declaration_list" | "file_scoped_namespace_declaration")
                && (!child.is_named() || field(n, "name") == Some(child)) => {}
            _ => {
                let ignorable = is_import_kind(k) || k.contains("comment");
                out.push((child.start_position().row + 1, child.end_position().row + 1, ignorable));
            }
        }
    }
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
            "for_statement" | "for_in_statement" | "while_statement" | "do_statement" | "enhanced_for_statement" | "foreach_statement"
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
    // Java calls the return type `type`, C# calls it `returns`.
    let ret = field(f, "return_type").or_else(|| field(f, "result")).or_else(|| field(f, "type")).or_else(|| field(f, "returns"));
    if let Some(ret) = ret {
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
            match options.split_once("method") {
                None => "GET".to_string(),
                // Only `method: 'POST'` names the method; `{ method }` or `method: m` decide it at runtime.
                Some((_, after)) => {
                    let value = after.trim_start().strip_prefix(':')?.trim_start();
                    let verb: String = value.strip_prefix(['\'', '"', '`'])?.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                    let verb = verb.to_uppercase();
                    if !HTTP_VERBS.contains(&verb.to_lowercase().as_str()) {
                        return None;
                    }
                    verb
                }
            }
        }
        _ => return None,
    };
    let dynamic = callee.kind() == "identifier";
    let Some(path) = literal_path(first, src) else {
        // `fetch(url)`: the URL is built at runtime. Other `x.get(var)` calls are usually maps.
        return dynamic.then_some((method, String::new()));
    };
    // A request path, not a map key or a config name.
    if path.starts_with('/') || path.starts_with("http") || path.starts_with("*/") {
        Some((method, path))
    } else if dynamic && path.starts_with('*') {
        Some((method, String::new()))
    } else {
        None
    }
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
        supers: Vec::new(),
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
    if lang == Lang::Yaml {
        return parse_yaml(path, src);
    }
    if lang == Lang::Terraform {
        return parse_terraform(path, src);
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
    // In Java and C# every kind of type holds members.
    let jvm = matches!(lang, Lang::Java | Lang::CSharp);
    let holds = |k: Kind| k.is_container() || (jvm && k.is_type_like());
    let mut supers: Vec<(String, String)> = Vec::new();
    while let Some((n, parent, up)) = stack.pop() {
        let mut next_parent = parent;
        let mut descend = true;
        if let Some(found) = classify(n, lang, src, parent.map(|p| defs[p].kind), up) {
            let (start_byte, end_byte, start_line, end_line, test) = outer_range(n, src);
            let container = found.container.or_else(|| {
                parent.filter(|&p| holds(defs[p].kind)).map(|p| match &defs[p].container {
                    Some(outer) if defs[p].kind == Kind::Namespace => format!("{outer}.{}", defs[p].name),
                    _ => defs[p].name.clone(),
                })
            });
            if jvm && found.kind.is_type_like() {
                supers.extend(super_types(n, src).into_iter().map(|s| (found.name.clone(), s)));
                supers.extend(container.clone().map(|outer| (found.name.clone(), outer)));
            }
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
            if holds(found.kind) {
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

    // Overloads share a name, so a before and after signature cannot be paired up.
    if jvm {
        let mut seen: std::collections::HashMap<(Option<String>, String), usize> = Default::default();
        for d in &defs {
            *seen.entry((d.container.clone(), d.name.clone())).or_default() += 1;
        }
        for d in &mut defs {
            if seen[&(d.container.clone(), d.name.clone())] > 1 {
                d.signature = None;
            }
        }
    }

    let mut top_spans = Vec::new();
    top_level(root, &mut top_spans);

    let mut file = ParsedFile { path: path.to_string(), lang, defs, refs: Vec::new(), supers, idents: HashSet::new(), imports: String::new(), top_spans, routes: Vec::new(), http_calls: Vec::new(), css_imports: Vec::new(), css_refs: Vec::new(), listeners: Vec::new(), emits: Vec::new(), entities: Vec::new(), sql_tables: Vec::new() };

    // Pass 2: identifiers, each attributed to the innermost definition around it.
    let name_positions: HashSet<(u32, u32)> =
        file.defs.iter().filter_map(|d| d.name_pos.map(|(r, c)| (r, c[0]))).collect();
    // A cursor walk avoids allocating a child list per node; this pass visits every node.
    let web = lang.family() == 0;
    let mut scan = may_declare_routes(src).then(RouteScan::default);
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
                    let namespace = lang == Lang::CSharp && in_namespace_name(&ancestors);
                    if import_depth.is_none() && !namespace && !name_positions.contains(&(row, cols[0])) {
                        let def = file.def_at_byte(n.start_byte());
                        let (call, mut member, mut scoped, self_recv, recv_ident) = shape(n, &ancestors, src);
                        let qualifier = if jvm { qualifier(n, &ancestors, src) } else { None };
                        // `Limits.MAX` reaches through a type, as `Limits::MAX` does.
                        if !call && member && qualifier.as_deref().is_some_and(|q| q.starts_with(char::is_uppercase)) {
                            (member, scoped) = (false, true);
                        }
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
                            qualifier,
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
            if let Some(sc) = scan.as_mut() {
                sc.visit(n, k, &ancestors, src, &file, lang);
            }
            if web && k == "decorator" {
                if let Some((name, path)) = decorator_call(n, src) {
                    let def = file.def_at_byte(n.start_byte());
                    match name.as_str() {
                        "Controller" => controllers.push((def, path)),
                        "RequestMapping" | "Route" if file.defs[def].kind == Kind::Class => controllers.push((def, path)),
                        _ if decorator_verb(&name).is_some() && file.defs[def].kind == Kind::Method => {
                            handlers.push((def, decorator_verb(&name).unwrap_or_default(), path))
                        }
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
        file.routes.push(Route { def, method, path: format!("{prefix}/{path}"), handler: None });
    }
    if let Some(found) = scan.take() {
        found.finish(&mut file);
    }
    if web {
        file_routes(&mut file, root, src);
    }
    Some(file)
}

/// Value of a YAML node with its tags and anchors stepped over.
fn yaml_value(mut n: Node) -> Node {
    while matches!(n.kind(), "block_node" | "flow_node") {
        match n.named_child(n.named_child_count().saturating_sub(1) as u32) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

fn yaml_scalar(n: Node, src: &[u8]) -> String {
    text(n, src).trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// Named entries of a mapping or sequence: (name, whole entry, name token, value).
/// A list item is named by its `name` or `id` key, or else its place as `[0]`.
fn yaml_entries<'a>(n: Node<'a>, src: &[u8]) -> Vec<(String, Node<'a>, Option<Node<'a>>, Option<Node<'a>>)> {
    let n = yaml_value(n);
    let mut c = n.walk();
    match n.kind() {
        "block_mapping" | "flow_mapping" => n
            .named_children(&mut c)
            .filter_map(|p| {
                let key = field(p, "key")?;
                Some((yaml_scalar(yaml_value(key), src), p, Some(key), field(p, "value")))
            })
            .collect(),
        "block_sequence" | "flow_sequence" => n
            .named_children(&mut c)
            .filter(|i| i.kind() != "comment")
            .enumerate()
            .map(|(i, item)| {
                let value = if item.kind() == "block_sequence_item" { item.named_child(0) } else { Some(item) };
                let named = value.and_then(|v| {
                    yaml_entries(v, src).into_iter().find(|e| e.0 == "name" || e.0 == "id").and_then(|e| e.3)
                });
                (named.map_or(format!("[{i}]"), |v| yaml_scalar(yaml_value(v), src)), item, None, value)
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Terraform: each top-level block is named as Terraform refers to it (`aws_s3_bucket.logs`,
/// `data.aws_ami.ubuntu`, `var.region`, `module.vpc`, `local.name`), and every reference inside
/// one, such as `var.region` or `aws_s3_bucket.logs.arn`, is kept for linking. A `.tfvars` file's
/// settings are named as they are written.
fn parse_terraform(path: &str, src: &[u8]) -> Option<ParsedFile> {
    let mut parser = Parser::new();
    parser.set_language(&Lang::Terraform.grammar()).ok()?;
    let tree = parser.parse(src, None)?;
    let root = tree.root_node();
    let mut file = ParsedFile {
        path: path.to_string(),
        lang: Lang::Terraform,
        defs: vec![Def {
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
        }],
        refs: Vec::new(),
        supers: Vec::new(),
        idents: HashSet::new(),
        imports: String::new(),
        top_spans: Vec::new(),
        routes: Vec::new(),
        http_calls: Vec::new(),
        css_imports: Vec::new(),
        css_refs: Vec::new(),
        listeners: Vec::new(),
        emits: Vec::new(),
        entities: Vec::new(),
        sql_tables: Vec::new(),
    };
    let add = |file: &mut ParsedFile, name: String, n: Node, at: Node| {
        let def = file.defs.len();
        file.defs.push(Def {
            name,
            container: None,
            kind: Kind::Block,
            start_byte: n.start_byte(),
            end_byte: n.end_byte(),
            start_line: n.start_position().row + 1,
            end_line: n.end_position().row + 1,
            name_pos: Some(position(at, src)),
            test: false,
            signature: None,
        });
        // `var.x`, `local.x`, `module.x` and `type.name` take two parts, `data.type.name` three.
        let mut stack = vec![n];
        while let Some(e) = stack.pop() {
            let mut c = e.walk();
            stack.extend(e.named_children(&mut c));
            if e.kind() != "variable_expr" {
                continue;
            }
            let mut parts = vec![text(e, src)];
            let mut next = e.next_named_sibling();
            while let Some(g) = next.filter(|g| g.kind() == "get_attr") {
                parts.extend(g.named_child(0).map(|i| text(i, src)));
                next = g.next_named_sibling();
            }
            let want = if parts[0] == "data" { 3 } else { 2 };
            if parts.len() < want {
                continue;
            }
            let name = parts[..want].join(".");
            let (row, cols) = position(e, src);
            file.idents.insert(name.clone());
            file.refs.push(Ref {
                name,
                def,
                byte: e.start_byte(),
                row,
                cols,
                call: false,
                member: false,
                scoped: false,
                self_recv: false,
                recv_ident: false,
                qualifier: None,
                ctx: Vec::new(),
            });
        }
    };
    let Some(body) = root.named_child(0).filter(|b| b.kind() == "body") else { return Some(file) };
    let mut c = body.walk();
    for item in body.named_children(&mut c) {
        let Some(id) = item.named_child(0).filter(|i| i.kind() == "identifier") else { continue };
        let kind = text(id, src);
        if item.kind() == "attribute" {
            add(&mut file, kind.to_string(), item, id);
            continue;
        }
        if item.kind() != "block" {
            continue;
        }
        let mut lc = item.walk();
        let labels: Vec<&str> = item
            .named_children(&mut lc)
            .skip(1)
            .take_while(|l| matches!(l.kind(), "string_lit" | "identifier"))
            .map(|l| text(l, src).trim_matches('"'))
            .collect();
        if kind == "locals" {
            let mut bc = item.walk();
            let attrs: Vec<Node> = item
                .named_children(&mut bc)
                .filter(|b| b.kind() == "body")
                .flat_map(|b| (0..b.named_child_count()).filter_map(move |i| b.named_child(i as u32)))
                .filter(|a| a.kind() == "attribute")
                .collect();
            for a in attrs {
                if let Some(at) = a.named_child(0) {
                    add(&mut file, format!("local.{}", text(at, src)), a, at);
                }
            }
            continue;
        }
        let prefix = match kind {
            "resource" => None,
            "variable" => Some("var"),
            k => Some(k),
        };
        let name = prefix.into_iter().chain(labels.iter().copied()).collect::<Vec<_>>().join(".");
        add(&mut file, name, item, id);
    }
    Some(file)
}

/// YAML keeps the keys of each document's top two levels, such as `jobs.test` or `services.api`.
/// A file with several documents names each by its `kind` and `metadata.name`, as Kubernetes does.
fn parse_yaml(path: &str, src: &[u8]) -> Option<ParsedFile> {
    let mut parser = Parser::new();
    parser.set_language(&Lang::Yaml.grammar()).ok()?;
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
    let mut key = |name: String, container: Option<String>, n: Node, at: Option<Node>| {
        // A block ends after its last newline, at column 0 of the next line.
        let (start, end) = (n.start_position(), n.end_position());
        let end_line = if end.column == 0 && end.row > start.row { end.row } else { end.row + 1 };
        defs.push(Def {
            name,
            container,
            kind: Kind::Key,
            start_byte: n.start_byte(),
            end_byte: n.end_byte(),
            start_line: start.row + 1,
            end_line,
            name_pos: at.map(|k| position(k, src)),
            test: false,
            signature: None,
        });
    };
    let mut c = root.walk();
    let docs: Vec<Node> = root.named_children(&mut c).filter(|d| d.kind() == "document").collect();
    for (i, doc) in docs.iter().enumerate() {
        let Some(body) = doc.named_children(&mut doc.walk()).find(|n| n.kind() != "comment") else { continue };
        let top = yaml_entries(body, src);
        let label = (docs.len() > 1).then(|| {
            fn get<'a>(es: &[(String, Node<'a>, Option<Node<'a>>, Option<Node<'a>>)], k: &str) -> Option<Node<'a>> {
                es.iter().find(|e| e.0 == k).and_then(|e| e.3)
            }
            let kind = get(&top, "kind").map(|v| yaml_scalar(yaml_value(v), src));
            let name = get(&top, "metadata").and_then(|m| get(&yaml_entries(m, src), "name").map(|v| yaml_scalar(yaml_value(v), src)));
            match (kind, name) {
                (Some(k), Some(n)) => format!("{k}/{n}"),
                (Some(k), None) => k,
                _ => format!("document {}", i + 1),
            }
        });
        for (name, n, at, value) in top {
            let inner = value.map(|v| yaml_entries(v, src)).unwrap_or_default();
            let path = label.as_ref().map_or(name.clone(), |l| format!("{l}.{name}"));
            key(name, label.clone(), n, at);
            for (sub, n, at, _) in inner {
                key(sub, Some(path.clone()), n, at);
            }
        }
    }
    Some(ParsedFile {
        path: path.to_string(),
        lang: Lang::Yaml,
        defs,
        refs: Vec::new(),
        supers: Vec::new(),
        idents: HashSet::new(),
        imports: String::new(),
        top_spans: Vec::new(),
        routes: Vec::new(),
        http_calls: Vec::new(),
        css_imports: Vec::new(),
        css_refs: Vec::new(),
        listeners: Vec::new(),
        emits: Vec::new(),
        entities: Vec::new(),
        sql_tables: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// HTTP routes declared in code or implied by a file's place in the tree.
// ---------------------------------------------------------------------------

/// `Get`, `get`, `GET`, `GetMapping` -> "GET".
fn decorator_verb(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let verb = lower.strip_suffix("mapping").unwrap_or(&lower);
    HTTP_VERBS.contains(&verb).then(|| verb.to_uppercase())
}

/// Cheap test that a file may declare a route: a quote followed by `/`, or by a verb and a space
/// and `/` (Go 1.22 patterns such as "GET /users/{id}"). Files that fail it are not parsed for routes.
pub fn may_declare_routes(src: &[u8]) -> bool {
    // Spring and ASP.NET paths need not start with `/`.
    if [&b"Mapping"[..], b"[Http", b"[Route("].iter().any(|m| src.windows(m.len()).any(|w| w == *m)) {
        return true;
    }
    let mut i = 0;
    while i + 1 < src.len() {
        if matches!(src[i], b'"' | b'\'' | b'`') {
            let mut j = i + 1;
            while j < src.len() && j < i + 9 && src[j].is_ascii_uppercase() {
                j += 1;
            }
            if src[i + 1] == b'/' || (j > i + 1 && j + 1 < src.len() && src[j] == b' ' && src[j + 1] == b'/') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// A string literal's content in any of the supported languages, with no interpolation.
fn str_lit(n: Node, src: &[u8]) -> Option<String> {
    let raw = text(n, src);
    let unquote = |s: &str| {
        let q = if s.starts_with("\"\"\"") || s.starts_with("'''") { 3 } else { 1 };
        s.get(q..s.len().checked_sub(q)?).map(str::to_string)
    };
    match n.kind() {
        "string" => {
            // Python prefix: r"..." is fine, f"..." and b"..." are not paths.
            let prefix: String = raw.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if prefix.to_ascii_lowercase().contains(['f', 'b']) {
                return None;
            }
            unquote(&raw[prefix.len()..])
        }
        "interpreted_string_literal" | "raw_string_literal" | "string_literal" => {
            raw.get(1..raw.len().checked_sub(1)?).map(str::to_string)
        }
        _ => None,
    }
}

/// What a call passes after the path.
#[derive(Debug)]
enum ArgDesc {
    /// A function, arrow function, closure or lambda written in place.
    Func,
    /// A name or `a.b.c` chain: last name and leftmost name.
    Name(String, String),
    Other,
}

fn arg_desc(n: Node, src: &[u8]) -> ArgDesc {
    match n.kind() {
        "arrow_function" | "function_expression" | "function" | "generator_function" | "func_literal" | "lambda"
        | "closure_expression" => ArgDesc::Func,
        "identifier" => ArgDesc::Name(text(n, src).to_string(), text(n, src).to_string()),
        "member_expression" | "selector_expression" | "scoped_identifier" => {
            let last = field(n, "property").or_else(|| field(n, "field")).or_else(|| field(n, "name"));
            let mut root = n;
            while let Some(o) = field(root, "object").or_else(|| field(root, "operand")).or_else(|| field(root, "path")) {
                root = o;
            }
            match last {
                Some(l) if root.kind() == "identifier" => ArgDesc::Name(text(l, src).to_string(), text(root, src).to_string()),
                _ => ArgDesc::Other,
            }
        }
        _ => ArgDesc::Other,
    }
}

/// True when `word` appears in `hay` as a whole identifier.
fn has_word(hay: &str, word: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    hay.match_indices(word).any(|(at, _)| {
        !hay[..at].chars().next_back().is_some_and(ident) && !hay[at + word.len()..].chars().next().is_some_and(ident)
    })
}

/// Names a request's config object or payload usually has; never a handler.
const NOT_HANDLERS: [&str; 12] = ["config", "cfg", "options", "opts", "params", "headers", "data", "body", "payload", "init", "settings", "query"];
/// Receivers whose `.get('/x', callback)` is a request, not a route.
const CLIENT_RECEIVERS: [&str; 10] = ["$", "jQuery", "http", "https", "axios", "request", "superagent", "got", "ky", "$http"];

#[derive(PartialEq)]
enum Mode {
    /// A later argument must be a function defined or imported here.
    Checked,
    /// Any named or inline handler will do (`HandleFunc`, which no client uses).
    Lenient,
    /// Already known to be a route.
    Direct,
}

struct Cand {
    def: usize,
    methods: Vec<String>,
    path: String,
    args: Vec<ArgDesc>,
    mode: Mode,
    handler: Option<String>,
    /// Variable the route is registered on, for group prefixes.
    recv: Option<String>,
    /// (parameter name, prefix) of enclosing `Route("/p", func(r) {...})` callbacks.
    scopes: Vec<(String, String)>,
    /// Start of the call, when it may also have been recorded as a request.
    call_byte: Option<usize>,
}

/// Route candidates collected during the walk and settled once imports are known.
#[derive(Default)]
struct RouteScan {
    cands: Vec<Cand>,
    /// (definition, variable) -> (parent variable, prefix) for router groups.
    groups: Vec<((usize, String), (Option<String>, String))>,
    /// Python candidates, whose prefix comes from the router variable.
    py: Vec<usize>,
}

impl RouteScan {
    fn visit(&mut self, n: Node, k: &str, ancestors: &[Node], src: &[u8], file: &ParsedFile, lang: Lang) {
        match (lang, k) {
            (Lang::TypeScript | Lang::Tsx | Lang::JavaScript, "call_expression") => self.js_call(n, src, file),
            (Lang::Python, "decorator") => self.py_decorator(n, src, file),
            (Lang::Python, "assignment") => self.py_assign(n, src),
            (Lang::Go, "call_expression") => self.go_call(n, ancestors, src, file),
            (Lang::Go, "short_var_declaration" | "assignment_statement") => self.go_group(n, src, file),
            (Lang::Rust, "call_expression") => self.rust_route(n, src, file),
            (Lang::Rust, "attribute_item") => self.rust_attr(n, src, file),
            (Lang::Java, "method_declaration") => self.spring_route(n, ancestors, src, file),
            (Lang::CSharp, "method_declaration") => self.aspnet_route(n, ancestors, src, file),
            (Lang::CSharp, "invocation_expression") => self.aspnet_map(n, src, file),
            (Lang::CSharp, "variable_declarator") => self.aspnet_group(n, src, file),
            _ => {}
        }
    }

    fn arg_list(n: Node) -> Vec<Node> {
        let Some(args) = field(n, "arguments") else { return Vec::new() };
        let mut w = args.walk();
        args.named_children(&mut w).filter(|a| !a.kind().contains("comment")).collect()
    }

    fn js_call(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let Some(callee) = field(n, "function").filter(|c| c.kind() == "member_expression") else { return };
        let Some(prop) = field(callee, "property") else { return };
        let verb = text(prop, src);
        if !HTTP_VERBS.contains(&verb) {
            return;
        }
        let object = field(callee, "object");
        if object.is_some_and(|o| o.kind() == "identifier" && CLIENT_RECEIVERS.contains(&text(o, src))) {
            return;
        }
        // `await client.get('/x', cb)`, `return ...` and `.then(...)` consume the result: a request.
        if let Some(p) = n.parent() {
            let pk = p.kind();
            let thenned = pk == "member_expression" && field(p, "property").is_some_and(|x| matches!(text(x, src), "then" | "catch" | "finally"));
            if pk == "await_expression" || pk == "return_statement" || thenned {
                return;
            }
        }
        let args = Self::arg_list(n);
        let def = file.def_at_byte(n.start_byte());
        let first_path = args.first().and_then(|a| literal_path(*a, src)).filter(|p| p.starts_with('/'));
        let (path, rest, call_byte) = match first_path {
            Some(p) => (p, &args[1..], Some(n.start_byte())),
            None => {
                // app.route('/x').get(handler)
                let mut cur = object;
                let mut path = None;
                while let Some(c) = cur.filter(|c| c.kind() == "call_expression") {
                    let Some(cc) = field(c, "function").filter(|f| f.kind() == "member_expression") else { break };
                    let name = field(cc, "property").map(|p| text(p, src)).unwrap_or("");
                    if name == "route" {
                        path = Self::arg_list(c).first().and_then(|a| literal_path(*a, src)).filter(|p| p.starts_with('/'));
                        break;
                    }
                    if !HTTP_VERBS.contains(&name) {
                        break;
                    }
                    cur = field(cc, "object");
                }
                match path {
                    Some(p) => (p, &args[..], None),
                    None => return,
                }
            }
        };
        let args: Vec<ArgDesc> = rest.iter().map(|a| arg_desc(*a, src)).collect();
        self.cands.push(Cand { def, methods: vec![verb.to_uppercase()], path, args, mode: Mode::Checked, handler: None, recv: None, scopes: Vec::new(), call_byte });
    }

    fn py_decorator(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let Some(call) = n.named_child(0).filter(|c| c.kind() == "call") else { return };
        let Some(callee) = field(call, "function").filter(|c| c.kind() == "attribute") else { return };
        let Some(attr) = field(callee, "attribute").map(|a| text(a, src)) else { return };
        let recv = field(callee, "object").filter(|o| o.kind() == "identifier").map(|o| text(o, src).to_string());
        if recv.as_deref().is_some_and(|r| matches!(r, "mock" | "mocker" | "patch" | "monkeypatch")) {
            return;
        }
        let Some(func) = n.parent().filter(|p| p.kind() == "decorated_definition").and_then(|p| field(p, "definition")) else { return };
        if func.kind() != "function_definition" {
            return;
        }
        let Some(name) = field(func, "name") else { return };
        let def = file.def_at_byte(name.start_byte());
        let Some(args) = field(call, "arguments") else { return };
        let mut w = args.walk();
        let items: Vec<Node> = args.named_children(&mut w).collect();
        let mut path = items.iter().find(|a| a.kind() == "string").and_then(|a| str_lit(*a, src));
        let mut methods: Vec<String> = Vec::new();
        for a in items.iter().filter(|a| a.kind() == "keyword_argument") {
            let (Some(key), Some(value)) = (field(*a, "name"), field(*a, "value")) else { continue };
            match text(key, src) {
                "path" if path.is_none() => path = str_lit(value, src),
                "methods" => {
                    let mut vw = value.walk();
                    methods.extend(value.named_children(&mut vw).filter_map(|m| str_lit(m, src)).map(|m| m.to_uppercase()));
                }
                _ => {}
            }
        }
        let Some(path) = path.filter(|p| p.starts_with('/') || p.is_empty()) else { return };
        let methods = if HTTP_VERBS.contains(&attr) {
            vec![attr.to_uppercase()]
        } else if matches!(attr, "route" | "api_route") {
            if methods.is_empty() { vec!["GET".to_string()] } else { methods }
        } else {
            return;
        };
        self.py.push(self.cands.len());
        self.cands.push(Cand { def, methods, path, args: Vec::new(), mode: Mode::Direct, handler: None, recv, scopes: Vec::new(), call_byte: None });
    }

    /// `router = APIRouter(prefix="/users")`, `bp = Blueprint("x", __name__, url_prefix="/users")`.
    fn py_assign(&mut self, n: Node, src: &[u8]) {
        let (Some(left), Some(right)) = (field(n, "left"), field(n, "right")) else { return };
        if left.kind() != "identifier" || right.kind() != "call" {
            return;
        }
        let Some(callee) = field(right, "function") else { return };
        let name = text(callee, src).rsplit('.').next().unwrap_or("");
        if !matches!(name, "APIRouter" | "Blueprint" | "Router") {
            return;
        }
        let Some(args) = field(right, "arguments") else { return };
        let mut w = args.walk();
        for a in args.named_children(&mut w).filter(|a| a.kind() == "keyword_argument") {
            let (Some(key), Some(value)) = (field(a, "name"), field(a, "value")) else { continue };
            if matches!(text(key, src), "prefix" | "url_prefix") {
                if let Some(p) = str_lit(value, src) {
                    self.groups.push(((0, text(left, src).to_string()), (None, p)));
                }
            }
        }
    }

    /// `g := r.Group("/api")`, `s := r.PathPrefix("/api").Subrouter()`.
    fn go_group(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let (Some(left), Some(right)) = (field(n, "left"), field(n, "right")) else { return };
        let (Some(var), Some(call)) = (left.named_child(0), right.named_child(0)) else { return };
        if left.named_child_count() != 1 || right.named_child_count() != 1 || var.kind() != "identifier" || call.kind() != "call_expression" {
            return;
        }
        let Some(sel) = field(call, "function").filter(|f| f.kind() == "selector_expression") else { return };
        let method = field(sel, "field").map(|f| text(f, src)).unwrap_or("");
        let operand = field(sel, "operand");
        let (parent, prefix) = match method {
            "Group" => {
                let Some(p) = Self::arg_list(call).first().and_then(|a| str_lit(*a, src)) else { return };
                (operand.filter(|o| o.kind() == "identifier").map(|o| text(o, src).to_string()), p)
            }
            "Subrouter" => {
                let Some(pc) = operand.filter(|o| o.kind() == "call_expression") else { return };
                let Some(ps) = field(pc, "function").filter(|f| f.kind() == "selector_expression") else { return };
                if field(ps, "field").map(|f| text(f, src)) != Some("PathPrefix") {
                    return;
                }
                let Some(p) = Self::arg_list(pc).first().and_then(|a| str_lit(*a, src)) else { return };
                (field(ps, "operand").filter(|o| o.kind() == "identifier").map(|o| text(o, src).to_string()), p)
            }
            _ => return,
        };
        let def = file.def_at_byte(n.start_byte());
        self.groups.push(((def, text(var, src).to_string()), (parent, prefix)));
    }

    fn go_call(&mut self, n: Node, ancestors: &[Node], src: &[u8], file: &ParsedFile) {
        let Some(callee) = field(n, "function") else { return };
        let (name, operand) = match callee.kind() {
            "selector_expression" => match field(callee, "field") {
                Some(f) => (text(f, src), field(callee, "operand")),
                None => return,
            },
            "identifier" => (text(callee, src), None),
            _ => return,
        };
        let args = Self::arg_list(n);
        let Some(first) = args.first().and_then(|a| str_lit(*a, src)) else { return };
        let lower = name.to_ascii_lowercase();
        let (methods, path, mode) = if HTTP_VERBS.contains(&lower.as_str()) && first.starts_with('/') {
            (vec![lower.to_uppercase()], first, Mode::Checked)
        } else if matches!(name, "HandleFunc" | "Handle") {
            let (method, path) = match first.split_once(' ') {
                Some((m, rest)) if !m.is_empty() && m.chars().all(|c| c.is_ascii_uppercase()) => (m.to_string(), rest.trim().to_string()),
                _ => ("*".to_string(), first),
            };
            if !path.starts_with('/') {
                return;
            }
            // gorilla: r.HandleFunc("/x", h).Methods("GET")
            let mut methods = vec![method];
            if let Some(chain) = n.parent().filter(|p| p.kind() == "selector_expression" && field(*p, "field").is_some_and(|f| text(f, src) == "Methods")) {
                if let Some(call) = chain.parent().filter(|c| c.kind() == "call_expression") {
                    let listed: Vec<String> = Self::arg_list(call).iter().filter_map(|a| str_lit(*a, src)).map(|m| m.to_uppercase()).collect();
                    if !listed.is_empty() {
                        methods = listed;
                    }
                }
            }
            (methods, path, Mode::Lenient)
        } else {
            return;
        };
        let def = file.def_at_byte(n.start_byte());
        // chi: r.Route("/api", func(r chi.Router) { r.Get("/x", h) })
        let mut scopes: Vec<(String, String)> = Vec::new();
        for (i, a) in ancestors.iter().enumerate() {
            if a.kind() != "func_literal" || i < 2 || ancestors[i - 1].kind() != "argument_list" {
                continue;
            }
            let Some(call) = ancestors[i - 1].parent().filter(|c| c.kind() == "call_expression") else { continue };
            let Some(sel) = field(call, "function").filter(|f| f.kind() == "selector_expression") else { continue };
            if field(sel, "field").map(|f| text(f, src)) != Some("Route") {
                continue;
            }
            let lit = Self::arg_list(call).first().and_then(|x| str_lit(*x, src));
            let param = field(*a, "parameters")
                .and_then(|p| p.named_child(0))
                .and_then(|d| field(d, "name").or_else(|| d.named_child(0)))
                .map(|x| text(x, src).to_string());
            let outer = field(sel, "operand").filter(|o| o.kind() == "identifier").map(|o| text(o, src).to_string());
            let base = outer.and_then(|o| scopes.iter().rev().find(|(p, _)| *p == o).map(|(_, pre)| pre.clone())).unwrap_or_default();
            if let (Some(param), Some(lit)) = (param, lit) {
                scopes.push((param, format!("{}/{}", base.trim_end_matches('/'), lit.trim_start_matches('/'))));
            }
        }
        let recv = operand.filter(|o| o.kind() == "identifier").map(|o| text(o, src).to_string());
        let args: Vec<ArgDesc> = args[1..].iter().map(|a| arg_desc(*a, src)).collect();
        self.cands.push(Cand { def, methods, path, args, mode, handler: None, recv, scopes, call_byte: None });
    }

    /// axum: `.route("/users/:id", get(list).post(create))`.
    fn rust_route(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let Some(callee) = field(n, "function") else { return };
        let name = match callee.kind() {
            "field_expression" => field(callee, "field").map(|f| text(f, src)),
            "scoped_identifier" => field(callee, "name").map(|f| text(f, src)),
            "identifier" => Some(text(callee, src)),
            _ => None,
        };
        if name != Some("route") {
            return;
        }
        let args = Self::arg_list(n);
        let (Some(path), Some(router)) = (args.first().and_then(|a| str_lit(*a, src)).filter(|p| p.starts_with('/')), args.get(1)) else { return };
        let def = file.def_at_byte(n.start_byte());
        let mut cur = *router;
        while cur.kind() == "call_expression" {
            let Some(f) = field(cur, "function") else { break };
            let (verb, next) = match f.kind() {
                "identifier" => (text(f, src), None),
                "scoped_identifier" => (field(f, "name").map(|x| text(x, src)).unwrap_or(""), None),
                "field_expression" => (field(f, "field").map(|x| text(x, src)).unwrap_or(""), field(f, "value")),
                _ => break,
            };
            let method = if HTTP_VERBS.contains(&verb) {
                Some(verb.to_uppercase())
            } else if verb == "any" {
                Some("*".to_string())
            } else {
                None
            };
            if let Some(method) = method {
                let handler = match Self::arg_list(cur).first().map(|a| arg_desc(*a, src)) {
                    Some(ArgDesc::Func) => Some(None),
                    Some(ArgDesc::Name(last, _)) => Some(Some(last)),
                    _ => None,
                };
                if let Some(handler) = handler {
                    self.cands.push(Cand { def, methods: vec![method], path: path.clone(), args: Vec::new(), mode: Mode::Direct, handler, recv: None, scopes: Vec::new(), call_byte: None });
                }
            }
            match next {
                Some(v) => cur = v,
                None => break,
            }
        }
    }

    /// actix and rocket: `#[get("/users/{id}")] async fn show() {}`.
    fn rust_attr(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let raw = text(n, src);
        let Some(body) = raw.strip_prefix("#[").and_then(|r| r.strip_suffix(']')) else { return };
        let Some((name, rest)) = body.split_once('(') else { return };
        let verb = name.trim().rsplit("::").next().unwrap_or("");
        if !HTTP_VERBS.contains(&verb) {
            return;
        }
        let Some(q) = rest.find('"') else { return };
        let Some(len) = rest[q + 1..].find('"') else { return };
        let path = rest[q + 1..q + 1 + len].to_string();
        if !path.starts_with('/') {
            return;
        }
        let mut next = n.next_named_sibling();
        while let Some(s) = next.filter(|s| s.kind() == "attribute_item" || s.kind().contains("comment")) {
            next = s.next_named_sibling();
        }
        let Some(func) = next.filter(|f| f.kind() == "function_item") else { return };
        let Some(fname) = field(func, "name") else { return };
        let def = file.def_at_byte(fname.start_byte());
        self.cands.push(Cand { def, methods: vec![verb.to_uppercase()], path, args: Vec::new(), mode: Mode::Direct, handler: None, recv: None, scopes: Vec::new(), call_byte: None });
    }

    /// Spring: `@GetMapping("/{id}")` on a method, under the class's `@RequestMapping("/users")`.
    /// A path that is not written out as a string is unknown, so nothing is added for it.
    fn spring_route(&mut self, n: Node, ancestors: &[Node], src: &[u8], file: &ParsedFile) {
        let mine = spring_annotations(n, src);
        let Some(class) = ancestors.iter().rev().find(|a| matches!(a.kind(), "class_declaration" | "record_declaration" | "interface_declaration" | "enum_declaration")) else { return };
        let above = spring_annotations(*class, src);
        // A Feign client's mappings describe requests it sends.
        if above.iter().any(|(name, _)| *name == "FeignClient") {
            return;
        }
        let prefixes = match above.iter().find(|(name, _)| *name == "RequestMapping") {
            Some((_, a)) => match spring_paths(*a, src) {
                Some(p) => p,
                None => return,
            },
            None => vec![String::new()],
        };
        let Some(name) = field(n, "name") else { return };
        let def = file.def_at_byte(name.start_byte());
        for (name, annotation) in mine {
            let methods = match name {
                "RequestMapping" => spring_methods(annotation, src),
                _ => match name.strip_suffix("Mapping").filter(|_| name.ends_with("Mapping")).and_then(decorator_verb) {
                    Some(verb) => vec![verb],
                    None => continue,
                },
            };
            let Some(paths) = spring_paths(annotation, src) else { continue };
            for prefix in &prefixes {
                for path in &paths {
                    let full = format!("{}/{}", prefix.trim_end_matches('/'), path.trim_start_matches('/'));
                    self.direct(def, methods.clone(), full, None);
                }
            }
        }
    }

    /// ASP.NET Core attribute routing: `[HttpGet("{id}")]` under the class's `[Route("api/[controller]")]`.
    fn aspnet_route(&mut self, n: Node, ancestors: &[Node], src: &[u8], file: &ParsedFile) {
        let mine = attributes(n, src);
        let verbs: Vec<(String, Option<Option<String>>)> = mine
            .iter()
            .filter_map(|(name, arg)| Some((name.strip_prefix("Http").and_then(decorator_verb)?, arg.clone())))
            .collect();
        if verbs.is_empty() {
            return;
        }
        let Some(class) = ancestors.iter().rev().find(|a| a.kind() == "class_declaration") else { return };
        let (Some(class_name), Some(name)) = (field(*class, "name"), field(n, "name")) else { return };
        let class_name = text(class_name, src);
        let controller = class_name.strip_suffix("Controller").unwrap_or(class_name);
        let method_name = text(name, src);
        let action = method_name.strip_suffix("Async").unwrap_or(method_name);
        let prefixes: Vec<Option<String>> = attributes(*class, src).into_iter().filter(|(a, _)| a == "Route").filter_map(|(_, p)| p).collect();
        // A template that is not a plain string leaves the path unknown.
        if prefixes.iter().any(Option::is_none) {
            return;
        }
        let prefixes: Vec<String> = prefixes.into_iter().flatten().collect();
        let own_route = mine.iter().find(|(a, _)| a == "Route").and_then(|(_, p)| p.clone());
        let def = file.def_at_byte(name.start_byte());
        for (verb, template) in verbs {
            let template = match template.or_else(|| own_route.clone()) {
                Some(Some(t)) => Some(t),
                Some(None) => continue,
                None => None,
            };
            // With no template anywhere the path is decided by conventions set elsewhere.
            if template.is_none() && prefixes.is_empty() {
                continue;
            }
            let template = template.unwrap_or_default();
            let rooted = template.starts_with('/') || template.starts_with("~/");
            let under = if rooted || prefixes.is_empty() { vec![String::new()] } else { prefixes.clone() };
            for prefix in under {
                let full = format!("{}/{}", prefix.trim_end_matches('/'), template.trim_start_matches('~').trim_start_matches('/'))
                    .replace("[controller]", controller)
                    .replace("[action]", action);
                self.direct(def, vec![verb.clone()], full, None);
            }
        }
    }

    /// Minimal APIs: `app.MapGet("/x", Handler)`, also on a `MapGroup` prefix.
    fn aspnet_map(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let Some((receiver, name)) = member_call(n, src) else { return };
        let Some(verb) = name.strip_prefix("Map").and_then(decorator_verb) else { return };
        let args = cs_args(n);
        let (Some(path), Some(handler)) = (args.first().and_then(|a| str_lit(*a, src)), args.get(1)) else { return };
        let handler = match handler.kind() {
            "lambda_expression" | "anonymous_method_expression" => None,
            "identifier" => Some(text(*handler, src).to_string()),
            // `Users.List` keeps its owner, so that only that type's method matches.
            "member_access_expression" if field(*handler, "expression").is_some_and(|e| e.kind() == "identifier") => {
                Some(text(*handler, src).to_string())
            }
            _ => return,
        };
        let def = file.def_at_byte(n.start_byte());
        let mut path = path;
        let mut recv = None;
        if receiver.kind() == "identifier" {
            recv = Some(text(receiver, src).to_string());
        } else if let Some((parent, prefix)) = map_group(receiver, src) {
            recv = parent;
            path = format!("{}/{}", prefix.trim_end_matches('/'), path.trim_start_matches('/'));
        }
        self.direct(def, vec![verb], path, handler);
        if let Some(c) = self.cands.last_mut() {
            c.recv = recv;
        }
    }

    /// `var users = app.MapGroup("/users");`
    fn aspnet_group(&mut self, n: Node, src: &[u8], file: &ParsedFile) {
        let Some(var) = field(n, "name") else { return };
        let Some(value) = n.named_child(n.named_child_count().saturating_sub(1) as u32) else { return };
        let Some(group) = map_group(value, src) else { return };
        let def = file.def_at_byte(n.start_byte());
        self.groups.push(((def, text(var, src).to_string()), group));
    }

    /// A route whose handler is already known.
    fn direct(&mut self, def: usize, methods: Vec<String>, path: String, handler: Option<String>) {
        let path = path.trim_end_matches('/').to_string();
        self.cands.push(Cand { def, methods, path, args: Vec::new(), mode: Mode::Direct, handler, recv: None, scopes: Vec::new(), call_byte: None });
    }

    fn prefix_of(&self, def: usize, var: &str, depth: usize) -> String {
        if depth > 6 {
            return String::new();
        }
        match self.groups.iter().rev().find(|((d, v), _)| *d == def && v == var) {
            Some((_, (parent, prefix))) => {
                let outer = parent.as_deref().map(|p| self.prefix_of(def, p, depth + 1)).unwrap_or_default();
                format!("{}/{}", outer.trim_end_matches('/'), prefix.trim_start_matches('/'))
            }
            None => String::new(),
        }
    }

    fn finish(self, file: &mut ParsedFile) {
        let mut as_routes: HashSet<usize> = HashSet::new();
        let mut out: Vec<Route> = Vec::new();
        for (i, c) in self.cands.iter().enumerate() {
            let handler = match c.mode {
                Mode::Direct => c.handler.clone(),
                _ => {
                    let known = |name: &str, root: &str| {
                        !NOT_HANDLERS.contains(&name)
                            && (file.defs.iter().any(|d| d.name == name && matches!(d.kind, Kind::Function | Kind::Method))
                                || has_word(&file.imports, name)
                                || (root != name && has_word(&file.imports, root)))
                    };
                    let qualifies = |a: &ArgDesc| match a {
                        ArgDesc::Func => true,
                        ArgDesc::Name(last, root) => (c.mode == Mode::Lenient && !NOT_HANDLERS.contains(&last.as_str())) || known(last, root),
                        ArgDesc::Other => false,
                    };
                    match c.args.iter().rev().find(|a| qualifies(a)) {
                        Some(ArgDesc::Name(last, _)) => Some(last.clone()),
                        Some(_) => None,
                        None => continue,
                    }
                }
            };
            let prefix = if self.py.contains(&i) {
                c.recv.as_deref().map(|r| self.prefix_of(0, r, 0)).unwrap_or_default()
            } else if let Some(r) = c.recv.as_deref() {
                match c.scopes.iter().rev().find(|(p, _)| p == r) {
                    Some((_, pre)) => pre.clone(),
                    None => self.prefix_of(c.def, r, 0),
                }
            } else {
                String::new()
            };
            if let Some(b) = c.call_byte {
                as_routes.insert(b);
            }
            for method in &c.methods {
                let (prefix, path) = (prefix.trim_matches('/'), c.path.trim_start_matches('/'));
                let path = if prefix.is_empty() { format!("/{path}") } else { format!("/{prefix}/{path}") };
                out.push(Route { def: c.def, method: method.clone(), path, handler: handler.clone() });
            }
        }
        file.http_calls.retain(|h| !as_routes.contains(&h.byte));
        file.routes.extend(out);
    }
}

/// (annotation name, annotation) on a Java declaration.
fn spring_annotations<'a, 's>(n: Node<'a>, src: &'s [u8]) -> Vec<(&'s str, Node<'a>)> {
    let mut w = n.walk();
    let Some(modifiers) = n.named_children(&mut w).find(|c| c.kind() == "modifiers") else { return Vec::new() };
    let mut w = modifiers.walk();
    modifiers
        .named_children(&mut w)
        .filter_map(|a| Some((text(field(a, "name")?, src).rsplit('.').next()?, a)))
        .collect()
}

/// `value` or `path` of a mapping annotation: `[""]` when it gives none, None when it is not
/// written out as strings.
fn spring_paths(annotation: Node, src: &[u8]) -> Option<Vec<String>> {
    let Some(args) = field(annotation, "arguments") else { return Some(vec![String::new()]) };
    let mut w = args.walk();
    for a in args.named_children(&mut w).filter(|a| !a.kind().contains("comment")) {
        let value = if a.kind() == "element_value_pair" {
            if !matches!(text(field(a, "key")?, src), "value" | "path") {
                continue;
            }
            field(a, "value")?
        } else {
            a
        };
        if value.kind() == "element_value_array_initializer" {
            let mut vw = value.walk();
            return value.named_children(&mut vw).map(|v| str_lit(v, src)).collect();
        }
        return str_lit(value, src).map(|p| vec![p]);
    }
    Some(vec![String::new()])
}

/// `method = RequestMethod.GET` of a `@RequestMapping`; any method when it names none.
fn spring_methods(annotation: Node, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(args) = field(annotation, "arguments") {
        let mut w = args.walk();
        for a in args.named_children(&mut w) {
            if field(a, "key").is_some_and(|k| text(k, src) == "method") {
                let value = field(a, "value").map(|v| text(v, src)).unwrap_or("");
                out.extend(
                    value
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .filter(|w| HTTP_VERBS.contains(&w.to_ascii_lowercase().as_str()))
                        .map(str::to_uppercase),
                );
            }
        }
    }
    if out.is_empty() {
        out.push("*".to_string());
    }
    out
}

/// C# attributes on a declaration: (name, first unnamed argument). The argument is
/// `Some(None)` when there is one that is not a plain string.
fn attributes(n: Node, src: &[u8]) -> Vec<(String, Option<Option<String>>)> {
    let mut out = Vec::new();
    let mut w = n.walk();
    for list in n.named_children(&mut w).filter(|c| c.kind() == "attribute_list") {
        let mut lw = list.walk();
        for a in list.named_children(&mut lw).filter(|c| c.kind() == "attribute") {
            let Some(name) = field(a, "name") else { continue };
            let name = text(name, src).rsplit('.').next().unwrap_or("").trim_end_matches("Attribute").to_string();
            let mut aw = a.walk();
            let args = a.named_children(&mut aw).find(|c| c.kind() == "attribute_argument_list");
            let first = args.and_then(|args| {
                let mut w = args.walk();
                args.named_children(&mut w)
                    .find(|x| x.kind() == "attribute_argument" && field(*x, "name").is_none())
                    .and_then(|x| x.named_child(0))
                    .map(|v| str_lit(v, src))
            });
            out.push((name, first));
        }
    }
    out
}

/// `receiver.Name(...)` in C#.
fn member_call<'a, 's>(n: Node<'a>, src: &'s [u8]) -> Option<(Node<'a>, &'s str)> {
    let callee = field(n, "function").filter(|f| f.kind() == "member_access_expression")?;
    Some((field(callee, "expression")?, text(field(callee, "name")?, src)))
}

/// The expressions passed to a C# call.
fn cs_args(n: Node) -> Vec<Node> {
    let Some(args) = field(n, "arguments") else { return Vec::new() };
    let mut w = args.walk();
    args.named_children(&mut w)
        .filter(|a| a.kind() == "argument")
        .filter_map(|a| a.named_child(a.named_child_count().saturating_sub(1) as u32))
        .collect()
}

/// (parent variable, prefix) of a `MapGroup("/x")` call, possibly followed by more calls.
fn map_group(mut n: Node, src: &[u8]) -> Option<(Option<String>, String)> {
    while n.kind() == "invocation_expression" {
        let (receiver, name) = member_call(n, src)?;
        if name == "MapGroup" {
            let prefix = cs_args(n).first().and_then(|a| str_lit(*a, src))?;
            let parent = (receiver.kind() == "identifier").then(|| text(receiver, src).to_string());
            return Some((parent, prefix));
        }
        n = receiver;
    }
    None
}

/// Segment of a file-based route path: `[id]` -> `:id`, `[...slug]` -> `*`; groups and slots vanish.
fn file_segment(s: &str) -> Option<String> {
    if (s.starts_with('(') && s.ends_with(')')) || s.starts_with('@') {
        return None;
    }
    if s.starts_with("[[") || s.starts_with("[...") {
        return Some("*".to_string());
    }
    if let Some(p) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return Some(format!(":{p}"));
    }
    Some(s.to_string())
}

/// Routes that follow from where the file sits: Next.js, SvelteKit and Nuxt/Nitro.
fn file_routes(file: &mut ParsedFile, root: Node, src: &[u8]) {
    if !matches!(file.lang, Lang::TypeScript | Lang::JavaScript) {
        return;
    }
    let path = file.path.clone();
    let parts: Vec<&str> = path.split('/').collect();
    let Some((last, dirs)) = parts.split_last() else { return };
    let Some((stem, _)) = last.rsplit_once('.') else { return };
    let after = |idx: usize| -> Vec<String> { dirs[idx + 1..].iter().filter_map(|s| file_segment(s)).collect() };
    let verbs: Vec<(usize, String)> = file
        .defs
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, d)| d.container.is_none() && matches!(d.kind, Kind::Function | Kind::Const) && matches!(d.name.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE"))
        .map(|(i, d)| (i, d.name.clone()))
        .collect();
    let join = |segs: Vec<String>| format!("/{}", segs.join("/"));
    let with_stem = |mut segs: Vec<String>, stem: &str| {
        if stem != "index" {
            segs.extend(file_segment(stem));
        }
        segs
    };
    let mut found: Vec<(usize, String, String)> = Vec::new();
    if stem == "route" || stem == "+server" {
        let base = if stem == "route" {
            dirs.iter().position(|d| *d == "app")
        } else {
            dirs.windows(2).position(|w| w[0] == "src" && w[1] == "routes").map(|i| i + 1)
        };
        if let Some(idx) = base {
            for (def, m) in &verbs {
                found.push((*def, m.clone(), join(after(idx))));
            }
        }
    } else {
        let default_def = || {
            let mut w = root.walk();
            for c in root.children(&mut w) {
                if c.kind() == "export_statement" && text(c, src).trim_start().starts_with("export default") {
                    if let Some(v) = field(c, "value").filter(|v| v.kind() == "identifier") {
                        let name = text(v, src);
                        return file.defs.iter().position(|d| d.name == name && d.container.is_none());
                    }
                    return Some(file.def_at_byte(c.start_byte()));
                }
            }
            None
        };
        if let Some(idx) = dirs.windows(2).position(|w| w[0] == "pages" && w[1] == "api") {
            if let Some(def) = default_def() {
                let mut segs = vec!["api".to_string()];
                segs.extend(after(idx + 1));
                found.push((def, "*".to_string(), join(with_stem(segs, stem))));
            }
        } else if let Some(idx) = dirs.windows(2).position(|w| w[0] == "server" && (w[1] == "api" || w[1] == "routes")) {
            if let Some(def) = default_def() {
                let mut segs: Vec<String> = if dirs[idx + 1] == "api" { vec!["api".to_string()] } else { Vec::new() };
                segs.extend(after(idx + 1));
                let (name, method) = match stem.rsplit_once('.') {
                    Some((n, m)) if HTTP_VERBS.contains(&m) => (n, m.to_uppercase()),
                    _ => (stem, "*".to_string()),
                };
                found.push((def, method, join(with_stem(segs, name))));
            }
        }
    }
    for (def, method, path) in found {
        file.routes.push(Route { def, method, path, handler: None });
    }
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
export async function send(method: string) { return fetch('/users/bulk', { method, credentials: 'include' }); }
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

    fn route_list(path: &str, lang: Lang, src: &str) -> Vec<String> {
        let f = parse(path, lang, src.as_bytes()).unwrap();
        f.routes
            .iter()
            .map(|r| match &r.handler {
                Some(h) => format!("{} {} -> {h}", r.method, r.path),
                None => format!("{} {}", r.method, r.path),
            })
            .collect()
    }

    fn call_list(path: &str, lang: Lang, src: &str) -> Vec<String> {
        let f = parse(path, lang, src.as_bytes()).unwrap();
        f.http_calls.iter().map(|c| format!("{} {}", c.method, c.path)).collect()
    }

    #[test]
    fn route_or_request_in_script_calls() {
        let src = "
import { listUsers } from './users';
import { config } from './cfg';
import { usersController } from './c';
function show(req, res) {}
const settings = { a: 1 };
app.get('/users', listUsers);
router.post('/users/:id', auth, show);
fastify.get('/inline', { schema }, async (req) => req.id);
app.put('/ctl', usersController.update);
app.route('/chain').get(show).post((req, res) => {});
api.get('/a', { params });
api.get('/b', config);
api.get('/c', settings);
client.get('/d', cfg.params);
map.get(key);
const r = await client.get('/e', show);
$.get('/f', function (d) {});
http.get('/g', (res) => {});
client.get('/h', show).then(x => x);
";
        assert_eq!(
            route_list("src/app.ts", Lang::TypeScript, src),
            vec![
                "GET /users -> listUsers",
                "POST /users/:id -> show",
                "GET /inline",
                "PUT /ctl -> update",
                "POST /chain",
                "GET /chain -> show",
            ]
        );
        assert_eq!(call_list("src/app.ts", Lang::TypeScript, src), vec!["GET /a", "GET /b", "GET /c", "GET /d", "GET /e", "GET /f", "GET /g", "GET /h"]);
    }

    #[test]
    fn dynamic_fetch_has_an_empty_path() {
        let src = "export const a = (u) => fetch(u); export const b = () => fetch(`${base}/x`); export const c = () => fetch(`${u}`, { method: 'POST' }); const d = m.get(k);";
        assert_eq!(call_list("a.ts", Lang::TypeScript, src), vec!["GET ", "GET */x", "POST "]);
    }

    #[test]
    fn decorator_routes_in_any_case() {
        let src = "
@Controller('users')
class A {
  @Get() all() {}
  @get(':id') one() {}
  @PostMapping('bulk') bulk() {}
  @DELETE(':id') drop() {}
}
@RequestMapping('orders')
class B {
  @Put('x') put() {}
}
";
        assert_eq!(route_list("a.ts", Lang::TypeScript, src), vec!["GET users/", "GET users/:id", "POST users/bulk", "DELETE users/:id", "PUT orders/x"]);
    }

    #[test]
    fn python_routes() {
        let src = r#"
from fastapi import APIRouter
router = APIRouter(prefix="/users")
bp = Blueprint("b", __name__, url_prefix="/shop")

@app.get("/health")
def health(): pass

@router.post("/{user_id}/invite")
async def invite(user_id: int): pass

@bp.route("/items", methods=["GET", "POST"])
def items(): pass

@app.route("/plain")
def plain(): pass

@mock.patch("/dev/null")
def test_x(): pass

@app.get(f"/dyn/{x}")
def dyn(): pass
"#;
        assert_eq!(
            route_list("app.py", Lang::Python, src),
            vec!["GET /health", "POST /users/{user_id}/invite", "GET /shop/items", "POST /shop/items", "GET /plain"]
        );
        let f = parse("app.py", Lang::Python, src.as_bytes()).unwrap();
        assert_eq!(f.defs[f.routes[0].def].name, "health");
    }

    #[test]
    fn go_routes() {
        let src = r#"package main
import ("net/http"; "x/handlers")
func list(w http.ResponseWriter, r *http.Request) {}
func main() {
	r := gin.New()
	r.GET("/users", list)
	r.POST("/users/:id", handlers.Create)
	api := r.Group("/api")
	v1 := api.Group("/v1")
	v1.DELETE("/items/:id", list)
	c.Get("/chi-inline", func(w http.ResponseWriter, r *http.Request) {})
	mux.HandleFunc("GET /go/{id}", list)
	mux.HandleFunc("/any", other)
	http.HandleFunc("/plain", list)
	gm.HandleFunc("/g", list).Methods("PUT", "PATCH")
	r.Route("/outer", func(r chi.Router) {
		r.Get("/in", list)
	})
	client.Post("/api/x", "application/json", buf)
	resp, _ := http.Get("/y")
}
"#;
        assert_eq!(
            route_list("main.go", Lang::Go, src),
            vec![
                "GET /users -> list",
                "POST /users/:id -> Create",
                "DELETE /api/v1/items/:id -> list",
                "GET /chi-inline",
                "GET /go/{id} -> list",
                "* /any -> other",
                "* /plain -> list",
                "PUT /g -> list",
                "PATCH /g -> list",
                "GET /outer/in -> list",
            ]
        );
    }

    #[test]
    fn rust_routes() {
        let src = r#"
use axum::routing::{get, post};
async fn list() {}
#[get("/actix/{id}")]
async fn show() {}
fn app() -> Router {
    Router::new().route("/users/:id", get(list).post(create)).route("/closure", get(|| async {})).route("/x", get(h.layer(l)))
}
"#;
        assert_eq!(route_list("a.rs", Lang::Rust, src), vec!["GET /actix/{id}", "GET /closure", "POST /users/:id -> create", "GET /users/:id -> list"]);
    }

    #[test]
    fn file_based_routes() {
        let verbs = "export async function GET() {}\nexport const POST = async () => {};\n";
        let r = |p: &str, src: &str| route_list(p, Lang::TypeScript, src);
        assert_eq!(r("web/src/app/api/users/[id]/route.ts", verbs), vec!["GET /api/users/:id", "POST /api/users/:id"]);
        assert_eq!(r("app/(shop)/docs/[...slug]/route.ts", verbs), vec!["GET /docs/*", "POST /docs/*"]);
        assert_eq!(r("src/routes/api/items/+server.ts", verbs), vec!["GET /api/items", "POST /api/items"]);
        assert_eq!(r("pages/api/users/index.ts", "export default function handler(req, res) {}"), vec!["* /api/users"]);
        assert_eq!(r("pages/api/users/[id].ts", "export default function handler(req, res) {}"), vec!["* /api/users/:id"]);
        assert_eq!(r("server/api/users/[id].get.ts", "export default defineEventHandler(() => 1)"), vec!["GET /api/users/:id"]);
        assert_eq!(r("server/routes/ping.ts", "export default defineEventHandler(() => 1)"), vec!["* /ping"]);
        assert!(r("src/lib/route.ts", verbs).is_empty());
    }

    #[test]
    fn may_declare_routes_prefilter() {
        assert!(may_declare_routes(b"app.get('/x', h)"));
        assert!(may_declare_routes(b"HandleFunc(\"GET /x\", h)"));
        assert!(!may_declare_routes(b"let a = \"hello world\"; let b = 4 / 2;"));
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

    #[test]
    fn java_and_csharp_shapes() {
        let java = b"class A extends B { void run(int a) { if (a > 0) { go(); } for (var x : xs) { this.stop(); } Math.max(a, 1); new C<String>(); } void f(int a) {} void f() {} }";
        let f = parse("A.java", Lang::Java, java).unwrap();
        assert_eq!(names(&f), ["A", "A.run", "A.f", "A.f"]);
        assert_eq!(f.supers, [("A".to_string(), "B".to_string())]);
        let r = |n: &str| f.refs.iter().find(|r| r.name == n).unwrap();
        assert!(r("go").call && r("go").self_recv && r("go").ctx[0].label == "(a > 0)");
        assert!(r("stop").self_recv && r("stop").ctx[0].kind == CtxKind::Loop);
        assert_eq!(r("max").qualifier.as_deref(), Some("Math"));
        assert!(r("C").call && !r("C").member);
        // Overloads cannot be paired up, so they carry no signature.
        assert!(f.defs.iter().filter(|d| d.name == "f").all(|d| d.signature.is_none()));

        let cs = b"namespace N.M { class A : B { int P { get; } void Run() { foreach (var x in xs) { Go<int>(); } a?.Stop(); base.Run(); var y = Limits.Max; } } }";
        let f = parse("A.cs", Lang::CSharp, cs).unwrap();
        assert_eq!(names(&f), ["A", "A.P", "A.Run"]);
        let r = |n: &str| f.refs.iter().find(|r| r.name == n).unwrap();
        assert!(r("Go").call && r("Go").self_recv && r("Go").ctx[0].label.starts_with("foreach"));
        assert!(r("Stop").call && r("Stop").member && !r("Stop").self_recv);
        assert!(r("Max").scoped && !r("Max").member);
        assert!(!f.refs.iter().any(|r| r.name == "M"));
    }

    #[test]
    fn spring_and_aspnet_routes() {
        let java = r#"
@RequestMapping(path = {"/a", "/b"})
class C {
    @GetMapping void all() {}
    @PatchMapping("{id}") void patch() {}
    @RequestMapping("/any") void any() {}
    @GetMapping(Paths.X) void unknown() {}
}
"#;
        assert_eq!(route_list("C.java", Lang::Java, java), ["GET /a", "GET /b", "PATCH /a/{id}", "PATCH /b/{id}", "* /a/any", "* /b/any"]);
        let cs = r#"
[Route("api/[controller]")]
class UsersController {
    [HttpGet] public void All() {}
    [HttpDelete("{id}")] public void Drop() {}
    [HttpPost, Route("[action]")] public void ImportAsync() {}
    [HttpGet("/health")] public void Health() {}
    [HttpGet(Routes.X)] public void Unknown() {}
}
class Startup {
    void Map(WebApplication app) {
        var api = app.MapGroup("/api");
        var v1 = api.MapGroup("/v1");
        v1.MapGet("/items", Items.List);
        app.MapGroup("/g").MapPut("/x", Save);
        app.MapGet("/inline", () => 1);
    }
}
"#;
        assert_eq!(
            route_list("U.cs", Lang::CSharp, cs),
            [
                "GET /api/Users",
                "DELETE /api/Users/{id}",
                "POST /api/Users/Import",
                "GET /health",
                "GET /api/v1/items -> Items.List",
                "PUT /g/x -> Save",
                "GET /inline",
            ]
        );
    }

    #[test]
    fn yaml_keys() {
        let keys = |path: &str, src: &str| -> Vec<String> {
            let f = parse(path, Lang::Yaml, src.as_bytes()).unwrap();
            f.defs[1..].iter().map(|d| format!("{}.{} {}-{}", d.container.as_deref().unwrap_or(""), d.name, d.start_line, d.end_line)).collect()
        };
        let compose = "x-base: &base\n  restart: always\nservices:\n  api:\n    <<: *base\n    image: a\n  \"db\": !reset\n    image: b\n";
        assert_eq!(keys("compose.yaml", compose), [".x-base 1-2", "x-base.restart 2-2", ".services 3-8", "services.api 4-6", "services.db 7-8"]);
        let k8s = "kind: Deployment\nmetadata:\n  name: api\n---\nkind: Service\nspec: {}\n---\n- name: play\n  hosts: all\n- other\n";
        assert_eq!(
            keys("k.yaml", k8s),
            ["Deployment/api.kind 1-1", "Deployment/api.metadata 2-3", "Deployment/api.metadata.name 3-3", "Service.kind 5-5", "Service.spec 6-6", "document 3.play 8-9", "document 3.play.name 8-8", "document 3.play.hosts 9-9", "document 3.[1] 10-10"]
        );
        assert_eq!(Lang::from_path("pnpm-lock.yaml"), None);
        assert_eq!(Lang::from_path(".github/workflows/ci.yml"), Some(Lang::Yaml));
    }

    #[test]
    fn terraform_blocks() {
        let tf = "terraform {\n  required_version = \">= 1.5\"\n}\nprovider \"aws\" {\n  region = var.region\n}\ndata \"aws_ami\" \"ubuntu\" {}\nmodule \"vpc\" {\n  name = data.aws_ami.ubuntu.id\n  n = count.index\n}\n";
        let f = parse("main.tf", Lang::Terraform, tf.as_bytes()).unwrap();
        assert_eq!(names(&f), ["terraform", "provider.aws", "data.aws_ami.ubuntu", "module.vpc"]);
        let refs: Vec<_> = f.refs.iter().map(|r| (f.defs[r.def].name.as_str(), r.name.as_str())).collect();
        assert_eq!(refs, [("provider.aws", "var.region"), ("module.vpc", "count.index"), ("module.vpc", "data.aws_ami.ubuntu")]);
        let vars = parse("prod.tfvars", Lang::Terraform, b"region = \"ap-southeast-2\"\n").unwrap();
        assert_eq!(names(&vars), ["region"]);
    }
}
