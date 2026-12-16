//! Routes from a checked-in OpenAPI or Swagger spec: exact full paths, handlers named by `operationId`.

use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::BTreeMap;

/// One operation of the spec: HTTP method in upper case, full path (base path included), operationId.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Operation {
    pub method: String,
    pub path: String,
    pub operation_id: Option<String>,
}

#[derive(Deserialize)]
struct Doc {
    openapi: Option<IgnoredAny>,
    swagger: Option<IgnoredAny>,
    #[serde(rename = "basePath")]
    base_path: Option<String>,
    #[serde(default)]
    servers: Vec<Server>,
    #[serde(default)]
    paths: BTreeMap<String, PathItem>,
}

#[derive(Deserialize)]
struct Server {
    url: Option<String>,
}

#[derive(Deserialize, Default)]
struct PathItem {
    get: Option<Op>,
    post: Option<Op>,
    put: Option<Op>,
    patch: Option<Op>,
    delete: Option<Op>,
}

#[derive(Deserialize)]
struct Op {
    #[serde(rename = "operationId")]
    operation_id: Option<String>,
}

/// A file that may be a spec: `openapi`/`swagger` or `*.openapi` with a JSON or YAML extension.
pub fn is_spec_path(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let Some((stem, ext)) = base.rsplit_once('.') else { return false };
    matches!(ext, "json" | "yaml" | "yml") && (matches!(stem, "openapi" | "swagger") || stem.ends_with(".openapi"))
}

/// The path part of a server URL, or None when it cannot be used as a fixed prefix.
fn url_path(url: &str) -> Option<String> {
    let url = url.split(['?', '#']).next().unwrap_or("");
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("", |i| &rest[i..]),
        None => match url.strip_prefix("//") {
            Some(rest) => rest.find('/').map_or("", |i| &rest[i..]),
            None => url,
        },
    };
    clean_base(path)
}

fn clean_base(path: &str) -> Option<String> {
    if path.contains(['{', '}']) {
        return None;
    }
    let trimmed = path.trim_matches('/');
    Some(if trimmed.is_empty() { String::new() } else { format!("/{trimmed}") })
}

/// Parse a spec. None when the text is not JSON or YAML, or has neither an `openapi` nor a `swagger` key.
pub fn parse(path: &str, text: &str) -> Option<Vec<Operation>> {
    let doc: Doc = if path.to_ascii_lowercase().ends_with(".json") {
        serde_json::from_str(text).ok()?
    } else {
        serde_yaml_ng::from_str(text).ok()?
    };
    if doc.openapi.is_none() && doc.swagger.is_none() {
        return None;
    }
    let base = if let Some(b) = &doc.base_path {
        clean_base(b).unwrap_or_default()
    } else {
        let bases: Vec<Option<String>> = doc.servers.iter().filter_map(|s| s.url.as_deref()).map(url_path).collect();
        match bases.split_first() {
            Some((first, rest)) if rest.iter().all(|b| b == first) => first.clone().unwrap_or_default(),
            _ => String::new(),
        }
    };
    let mut out = Vec::new();
    for (p, item) in doc.paths {
        let path = format!("{base}/{}", p.trim_start_matches('/'));
        for (method, op) in [("GET", item.get), ("POST", item.post), ("PUT", item.put), ("PATCH", item.patch), ("DELETE", item.delete)] {
            if let Some(op) = op {
                out.push(Operation { method: method.to_string(), path: path.clone(), operation_id: op.operation_id.filter(|s| !s.is_empty()) });
            }
        }
    }
    Some(out)
}

/// Separator positions of an operationId that can split `{Container}{sep}{name}`.
fn splits(id: &str) -> impl Iterator<Item = usize> + '_ {
    id.char_indices().filter(|(_, c)| matches!(c, '_' | '.' | '#')).map(|(i, _)| i)
}

/// Texts one of which appears in the source of every file that could hold the handler.
/// Prefixes under four characters are skipped: they only matter for the "longest name" rule,
/// where a longer candidate always outranks them.
pub fn needles(id: &str) -> Vec<&str> {
    let mut out = vec![id];
    for i in splits(id) {
        if id[i + 1..].len() > 0 {
            out.push(&id[i + 1..]);
        }
        if i >= 4 {
            out.push(&id[..i]);
        }
    }
    out
}

/// Which definition handles `operation_id`, among `defs` of (name, container, handle). Only a unique
/// match at the first rule that finds any counts:
/// a. a name equal to the operationId;
/// b. `{Container}_{name}`, `{Container}.{name}` or `{Container}#{name}` for a member of that container;
/// c. `{name}_...`, taking the longest such name.
pub fn pick<T: Copy + PartialEq>(operation_id: &str, defs: &[(&str, Option<&str>, T)]) -> Option<T> {
    let unique = |mut c: Vec<T>| -> Option<T> {
        c.dedup();
        if c.len() == 1 { Some(c[0]) } else { None }
    };
    let a: Vec<T> = defs.iter().filter(|d| d.0 == operation_id).map(|d| d.2).collect();
    if !a.is_empty() {
        return unique(a);
    }
    let mut b: Vec<T> = Vec::new();
    for i in splits(operation_id) {
        let (container, name) = (&operation_id[..i], &operation_id[i + 1..]);
        for d in defs {
            let last = d.1.and_then(|c| c.rsplit(['.', ':', '\\', '/']).next());
            if d.0 == name && last == Some(container) && !b.contains(&d.2) {
                b.push(d.2);
            }
        }
    }
    if !b.is_empty() {
        return unique(b);
    }
    let longest = defs.iter().filter(|d| !d.0.is_empty() && operation_id.strip_prefix(d.0).is_some_and(|r| r.starts_with('_'))).map(|d| d.0.len()).max()?;
    let c: Vec<T> = defs
        .iter()
        .filter(|d| d.0.len() == longest && operation_id.strip_prefix(d.0).is_some_and(|r| r.starts_with('_')))
        .map(|d| d.2)
        .collect();
    unique(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(ops: &[Operation]) -> Vec<String> {
        ops.iter().map(|o| format!("{} {}", o.method, o.path)).collect()
    }

    #[test]
    fn spec_file_names() {
        for p in ["openapi.json", "api/Swagger.yaml", "docs/openapi.yml", "users.openapi.yaml", "a/b.openapi.json"] {
            assert!(is_spec_path(p), "{p}");
        }
        for p in ["openapi.txt", "package.json", "myopenapi.json", "openapi/readme.md", "swagger.ts"] {
            assert!(!is_spec_path(p), "{p}");
        }
    }

    #[test]
    fn json_openapi3() {
        let t = r#"{"openapi":"3.0.0","servers":[{"url":"https://x.io/api"}],"paths":{"/users/{id}":{"parameters":[],"get":{"operationId":"getUser"},"delete":{}},"/users":{"post":{"operationId":"make"},"options":{}}}}"#;
        let ops = parse("openapi.json", t).unwrap();
        assert_eq!(paths(&ops), ["POST /api/users", "GET /api/users/{id}", "DELETE /api/users/{id}"]);
        assert_eq!(ops[1].operation_id.as_deref(), Some("getUser"));
        assert_eq!(ops[2].operation_id, None);
    }

    #[test]
    fn yaml_with_numeric_keys() {
        let t = "openapi: 3.0.1\npaths:\n  /a:\n    get:\n      operationId: a\n      responses:\n        200:\n          description: ok\n";
        assert_eq!(paths(&parse("openapi.yaml", t).unwrap()), ["GET /a"]);
    }

    #[test]
    fn not_a_spec() {
        assert!(parse("openapi.json", r#"{"paths":{"/a":{"get":{}}}}"#).is_none());
        assert!(parse("openapi.yaml", "a: [").is_none());
    }

    #[test]
    fn swagger2_base_path() {
        let t = "swagger: '2.0'\nbasePath: /v1/\npaths:\n  /users:\n    get:\n      operationId: list\n";
        assert_eq!(paths(&parse("swagger.yml", t).unwrap()), ["GET /v1/users"]);
        let root = "swagger: '2.0'\nbasePath: /\npaths:\n  /users:\n    put: {}\n";
        assert_eq!(paths(&parse("swagger.yml", root).unwrap()), ["PUT /users"]);
    }

    #[test]
    fn openapi3_servers() {
        let doc = |servers: &str| format!("openapi: 3.0.0\nservers:\n{servers}paths:\n  /u:\n    get: {{}}\n");
        let same = doc("  - url: https://a.com/api\n  - url: /api/\n");
        assert_eq!(paths(&parse("openapi.yaml", &same).unwrap()), ["GET /api/u"]);
        let differ = doc("  - url: https://a.com/api\n  - url: https://b.com/v2\n");
        assert_eq!(paths(&parse("openapi.yaml", &differ).unwrap()), ["GET /u"]);
        let var = doc("  - url: https://a.com/{ver}\n");
        assert_eq!(paths(&parse("openapi.yaml", &var).unwrap()), ["GET /u"]);
        let host_var = doc("  - url: '{scheme}://a.com/api'\n");
        assert_eq!(paths(&parse("openapi.yaml", &host_var).unwrap()), ["GET /api/u"]);
        let none = "openapi: 3.0.0\npaths:\n  /u:\n    get: {}\n";
        assert_eq!(paths(&parse("openapi.yaml", none).unwrap()), ["GET /u"]);
    }

    #[test]
    fn handler_rules() {
        let defs: Vec<(&str, Option<&str>, u32)> = vec![
            ("getUser", None, 1),
            ("findOne", Some("UsersController"), 2),
            ("findOne", Some("OrdersController"), 3),
            ("get_user", None, 4),
            ("get", None, 5),
            ("get_user_api", None, 6),
        ];
        // a: exact name
        assert_eq!(pick("getUser", &defs), Some(1));
        // b: container and name, in each spelling
        assert_eq!(pick("UsersController_findOne", &defs), Some(2));
        assert_eq!(pick("OrdersController.findOne", &defs), Some(3));
        assert_eq!(pick("UsersController#findOne", &defs), Some(2));
        // c: the longest name followed by an underscore
        assert_eq!(pick("get_user_api_users__user_id__get", &defs), Some(6));
        assert_eq!(pick("get_user_by_id", &defs), Some(4));
    }

    #[test]
    fn handler_not_unique() {
        let twice: Vec<(&str, Option<&str>, u32)> = vec![("getUser", None, 1), ("getUser", Some("A"), 2)];
        assert_eq!(pick("getUser", &twice), None);
        let same_container: Vec<(&str, Option<&str>, u32)> = vec![("findOne", Some("a.UsersController"), 1), ("findOne", Some("b.UsersController"), 2)];
        assert_eq!(pick("UsersController_findOne", &same_container), None);
        let longest_twice: Vec<(&str, Option<&str>, u32)> = vec![("get_user", None, 1), ("get_user", None, 2), ("get", None, 3)];
        assert_eq!(pick("get_user_x", &longest_twice), None);
        // a first match that is not unique does not fall through to a later rule
        let shadow: Vec<(&str, Option<&str>, u32)> = vec![("a_b", None, 1), ("a_b", None, 2), ("b", Some("a"), 3)];
        assert_eq!(pick("a_b", &shadow), None);
        assert_eq!(pick("nothing", &twice), None);
    }
}
