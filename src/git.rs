//! Git plumbing: diff parsing and reading file contents from the work tree or a revision.

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// One hunk of a zero-context diff. Line numbers are 1-based and refer to the new file.
#[derive(Debug, Clone, PartialEq)]
pub struct Hunk {
    pub old_start: usize,
    /// Text of the removed lines.
    pub removed: Vec<String>,
    /// Text of the added lines.
    pub inserted: Vec<String>,
    pub new_start: usize,
    pub new_count: usize,
    pub old_count: usize,
    /// Added lines that are blank; they are not attributed to any symbol.
    pub blank_new: Vec<usize>,
    /// Removed lines that are not blank.
    pub old_nonblank: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone)]
pub struct FileDiff {
    /// New path, or the old path for a deleted file.
    pub path: String,
    pub old_path: Option<String>,
    pub status: Status,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
}

fn clean_path(raw: &str, prefix: &str) -> Option<String> {
    let raw = raw.split('\t').next().unwrap_or(raw).trim_end();
    let raw = raw.trim_matches('"');
    if raw == "/dev/null" {
        return None;
    }
    Some(raw.strip_prefix(prefix).unwrap_or(raw).to_string())
}

fn parse_range(s: &str) -> Option<(usize, usize)> {
    let s = &s[1..];
    let mut it = s.splitn(2, ',');
    let start = it.next()?.parse().ok()?;
    let count = match it.next() {
        Some(c) => c.parse().ok()?,
        None => 1,
    };
    Some((start, count))
}

/// Parse the output of `git diff -U0`.
pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut out: Vec<FileDiff> = Vec::new();
    let mut in_hunks = false;
    let mut next_new = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // `a/P b/P` when the path is unchanged; rename lines fix it up otherwise.
            let guess = if rest.len() >= 5 && rest.len() % 2 == 1 {
                let half = (rest.len() - 5) / 2;
                rest.get(2..2 + half).unwrap_or(rest).to_string()
            } else {
                rest.rsplit(" b/").next().unwrap_or(rest).to_string()
            };
            out.push(FileDiff {
                path: guess.trim_matches('"').to_string(),
                old_path: None,
                status: Status::Modified,
                binary: false,
                hunks: Vec::new(),
                added: 0,
                removed: 0,
            });
            in_hunks = false;
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        if line.starts_with("@@ ") {
            in_hunks = true;
            let mut parts = line.split(' ');
            parts.next();
            let old = parts.next().and_then(parse_range);
            let new = parts.next().and_then(parse_range);
            if let (Some((os, oc)), Some((ns, nc))) = (old, new) {
                cur.hunks.push(Hunk { old_start: os, removed: Vec::new(), inserted: Vec::new(), new_start: ns, new_count: nc, old_count: oc, blank_new: Vec::new(), old_nonblank: 0 });
                next_new = ns;
                cur.added += nc;
                cur.removed += oc;
            }
            continue;
        }
        if in_hunks {
            if let Some(h) = cur.hunks.last_mut() {
                if let Some(body) = line.strip_prefix('+') {
                    if body.trim().is_empty() {
                        h.blank_new.push(next_new);
                    }
                    next_new += 1;
                    h.inserted.push(body.to_string());
                } else if let Some(body) = line.strip_prefix('-') {
                    h.removed.push(body.to_string());
                    if !body.trim().is_empty() {
                        h.old_nonblank += 1;
                    }
                }
            }
            continue;
        }
        if line.starts_with("new file mode") {
            cur.status = Status::Added;
        } else if line.starts_with("deleted file mode") {
            cur.status = Status::Deleted;
        } else if let Some(p) = line.strip_prefix("rename from ") {
            cur.old_path = Some(p.trim_matches('"').to_string());
            cur.status = Status::Renamed;
        } else if let Some(p) = line.strip_prefix("rename to ") {
            cur.path = p.trim_matches('"').to_string();
            cur.status = Status::Renamed;
        } else if let Some(p) = line.strip_prefix("--- ") {
            if let Some(p) = clean_path(p, "a/") {
                if cur.status == Status::Deleted {
                    cur.path = p;
                } else if cur.status == Status::Renamed {
                    cur.old_path = Some(p);
                }
            }
        } else if let Some(p) = line.strip_prefix("+++ ") {
            if let Some(p) = clean_path(p, "b/") {
                cur.path = p;
            }
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            cur.binary = true;
        }
    }
    out
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .output()
        .context("failed to run git (is it installed?)")?;
    if !out.status.success() {
        bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Run a git command in `repo` and return its standard output.
pub fn run_git(repo: &Path, args: &[&str]) -> Result<String> {
    git(repo, args)
}

pub fn toplevel(repo: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(git(repo, &["rev-parse", "--show-toplevel"])?.trim()))
}

/// How a file changed in the year before this PR.
#[derive(Debug, Default, Serialize)]
pub struct History {
    pub commits: usize,
    pub authors: usize,
    /// Who made the most of those commits.
    pub top: String,
    /// Unix time of the latest one, 0 when there were none.
    pub last: i64,
}

/// One `git log` for every file this PR modifies, over the year up to `from`. Files with no commits in
/// that year get an empty entry. Empty when git fails.
// ponytail: per file, not per symbol; `git log -L` per symbol is one history walk each.
pub fn history(root: &Path, from: &str, diffs: &[FileDiff]) -> std::collections::BTreeMap<String, History> {
    use std::collections::{BTreeMap, HashMap};
    let files: Vec<&str> = diffs.iter().filter(|d| d.status == Status::Modified).map(|d| d.path.as_str()).take(1000).collect();
    let mut out: BTreeMap<String, History> = BTreeMap::new();
    if files.is_empty() {
        return out;
    }
    let mut args = vec!["log", "--no-merges", "--since=1.year", "--format=%x01%an%x09%at", "--name-only", from, "--"];
    args.extend(&files);
    let Ok(text) = git(root, &args) else { return out };
    let mut people: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    let (mut who, mut at) = ("", 0i64);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('\u{1}') {
            let (a, t) = rest.split_once('\t').unwrap_or((rest, "0"));
            (who, at) = (a, t.parse().unwrap_or(0));
        } else if !line.is_empty() {
            let h = out.entry(line.to_string()).or_default();
            h.commits += 1;
            h.last = h.last.max(at);
            *people.entry(line).or_default().entry(who).or_default() += 1;
        }
    }
    for (file, by) in people {
        let h = out.get_mut(file).unwrap();
        h.authors = by.len();
        h.top = by.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))).map(|(n, _)| n.to_string()).unwrap_or_default();
    }
    for f in files {
        out.entry(f.to_string()).or_default();
    }
    out
}

/// Pick a base branch when the user did not name one.
pub fn default_base(root: &Path) -> Result<String> {
    if let Ok(s) = git(root, &["rev-parse", "--abbrev-ref", "origin/HEAD"]) {
        let s = s.trim();
        if !s.is_empty() && s != "origin/HEAD" {
            return Ok(s.to_string());
        }
    }
    for cand in ["origin/main", "origin/master", "main", "master"] {
        if git(root, &["rev-parse", "--verify", "--quiet", cand]).is_ok() {
            return Ok(cand.to_string());
        }
    }
    Err(anyhow!("could not guess the base branch; pass --base <ref>"))
}

pub fn merge_base(root: &Path, base: &str, head: &str) -> Result<String> {
    Ok(git(root, &["merge-base", base, head])
        .with_context(|| format!("no merge base between {base} and {head}"))?
        .trim()
        .to_string())
}

/// Zero-context diff from `from` to `head`, or to the work tree when `head` is None.
pub fn diff(root: &Path, from: &str, head: Option<&str>) -> Result<Vec<FileDiff>> {
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-U0", "-M", from];
    if let Some(h) = head {
        args.push(h);
    }
    Ok(parse_diff(&git(root, &args)?))
}

/// Where file contents for the "after" side come from.
pub enum Source {
    WorkTree { root: PathBuf },
    Rev { root: PathBuf, rev: String, cat: Option<CatFile> },
}

pub struct CatFile {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for CatFile {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Source {
    pub fn new(root: &Path, rev: Option<&str>) -> Source {
        match rev {
            None => Source::WorkTree { root: root.to_path_buf() },
            Some(r) => Source::Rev { root: root.to_path_buf(), rev: r.to_string(), cat: None },
        }
    }

    pub fn list_files(&self) -> Result<Vec<String>> {
        let out = match self {
            Source::WorkTree { root } => {
                git(root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?
            }
            Source::Rev { root, rev, .. } => git(root, &["ls-tree", "-r", "-z", "--name-only", rev])?,
        };
        Ok(out.split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect())
    }

    pub fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        match self {
            Source::WorkTree { root } => std::fs::read(root.join(path)).ok(),
            Source::Rev { root, rev, cat } => {
                if path.contains('\n') {
                    return None;
                }
                if cat.is_none() {
                    let mut child = Command::new("git")
                        .arg("-C")
                        .arg(&*root)
                        .args(["cat-file", "--batch"])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()
                        .ok()?;
                    let stdin = child.stdin.take()?;
                    let stdout = BufReader::new(child.stdout.take()?);
                    *cat = Some(CatFile { child, stdin, stdout });
                }
                let c = cat.as_mut()?;
                writeln!(c.stdin, "{rev}:{path}").ok()?;
                c.stdin.flush().ok()?;
                let mut header = String::new();
                c.stdout.read_line(&mut header).ok()?;
                let mut parts = header.trim_end().split(' ');
                let _oid = parts.next()?;
                let kind = parts.next()?;
                if kind == "missing" {
                    return None;
                }
                let size: usize = parts.next()?.parse().ok()?;
                let mut buf = vec![0u8; size + 1];
                c.stdout.read_exact(&mut buf).ok()?;
                buf.truncate(size);
                (kind == "blob").then_some(buf)
            }
        }
    }
}

/// One token of a changed line, with the whitespace that came before it.
struct Tok<'a> {
    text: &'a str,
    space: bool,
    /// First token of its line.
    brk: bool,
}

/// Words, string literals and line comments are whole tokens; everything else is one character.
/// A quote that does not close on its line takes the rest of the line with it.
fn tokens<'a>(lines: &[&'a str], hash_comments: bool) -> Vec<Tok<'a>> {
    let mut out = Vec::new();
    for line in lines {
        let (mut rest, mut brk) = (*line, true);
        loop {
            let trimmed = rest.trim_start();
            let space = trimmed.len() < rest.len();
            let Some(first) = trimmed.chars().next() else { break };
            let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            let len = if word(first) {
                trimmed.find(|c| !word(c)).unwrap_or(trimmed.len())
            } else if matches!(first, '"' | '\'' | '`') {
                let mut escaped = false;
                let close = trimmed.char_indices().skip(1).find(|&(_, c)| {
                    let end = c == first && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                });
                close.map_or(trimmed.len(), |(i, _)| i + 1)
            } else if trimmed.starts_with("//") || (hash_comments && first == '#') {
                trimmed.trim_end().len()
            } else {
                first.len_utf8()
            };
            out.push(Tok { text: &trimmed[..len], space, brk });
            rest = &trimmed[len..];
            brk = false;
        }
    }
    out
}

/// True when two token lists differ only in whitespace that cannot change what the code does.
fn same_tokens(a: &[Tok], b: &[Tok], css: bool, jsx: bool) -> bool {
    const OPERATORS: &str = "+-*/<>=!&|^%.?:~";
    let operator = |t: &str| t.len() == 1 && OPERATORS.contains(t);
    let word = |t: &str| t.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$');
    let is = |t: &str, set: &[&str]| set.contains(&t);
    a.len() == b.len()
        && a.iter().zip(b).enumerate().all(|(i, (x, y))| {
            if x.text != y.text {
                return false;
            }
            if i == 0 || (x.brk == y.brk && (x.brk || x.space == y.space)) {
                return true;
            }
            let (prev, next) = (a[i - 1].text, x.text);
            // In JSX, whitespace beside a tag or an expression is text on the page.
            let shown = jsx && (is(prev, &[">", "}"]) || is(next, &["<", "{"]));
            if x.brk != y.brk {
                // A line can end a statement. Only move a break where the code plainly carries on.
                let carries_on = is(prev, &["(", "[", "{", ",", ".", "=", "+", "-", "*", "/", "&", "|", "?", ":", ";"])
                    || is(next, &[")", "]", "}", ".", ",", "?", ":", "&", "|", "else"])
                    || (next == "{" && prev == ")");
                return carries_on && !shown && !css;
            }
            // In CSS a space is a selector combinator or separates values, except around punctuation.
            let css_meaning = css && !(is(prev, &["{", "}", ";", ",", ">", ":"]) || is(next, &["{", "}", ";", ",", ">"]));
            let joins = operator(prev) && operator(next);
            let prefixes = word(prev) && next.starts_with(['"', '\'', '`']);
            !(shown || css_meaning || joins || prefixes)
        })
}

/// Whether a hunk only reformats: the removed and added text are equal but for whitespace that
/// cannot matter. Says no when unsure. The caller rules out lines inside multi-line strings.
pub fn formatting_only(removed: &[String], added: &[String], path: &str) -> bool {
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
    fn nonblank(lines: &[String]) -> Vec<&str> {
        lines.iter().map(String::as_str).filter(|l| !l.trim().is_empty()).collect()
    }
    let (old, new) = (nonblank(removed), nonblank(added));
    match ext {
        // YAML reads spacing inside a line too, so only trailing whitespace may differ.
        "yaml" | "yml" => old.len() == new.len() && old.iter().zip(&new).all(|(a, b)| a.trim_end() == b.trim_end()),
        // Indentation and line breaks are syntax.
        "py" => {
            let indent = |l: &str| l[..l.len() - l.trim_start().len()].to_string();
            old.len() == new.len()
                && old.iter().zip(&new).all(|(a, b)| indent(a) == indent(b) && same_tokens(&tokens(&[a], true), &tokens(&[b], true), false, false))
        }
        _ => {
            let hash = matches!(ext, "tf" | "tfvars");
            let jsx = matches!(ext, "tsx" | "jsx") || (ext == "js" && old.iter().chain(&new).any(|l| l.contains("</") || l.contains("/>")));
            let css = matches!(ext, "css" | "scss" | "less");
            let (old, new) = (tokens(&old, hash), tokens(&new, hash));
            // A slash may open a regular expression, where a space is matched. Comments and tags are told apart.
            let script = matches!(ext, "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs");
            let regex = |t: &[Tok]| {
                let at = |i: usize| t.get(i).map_or("", |t| t.text);
                (0..t.len()).any(|i| at(i) == "/" && !(i > 0 && matches!(at(i - 1), "*" | "<")) && !matches!(at(i + 1), "*" | ">"))
            };
            !(script && regex(&old)) && same_tokens(&old, &new, css, jsx)
        }
    }
}

/// A block of lines the PR took out of one place and put into another.
#[derive(Debug, PartialEq)]
pub struct Moved {
    /// Path and first line at the base.
    pub from_file: String,
    pub from_line: usize,
    /// Path and first line at the head.
    pub to_file: String,
    pub to_line: usize,
    pub len: usize,
}

/// An unbroken run of non-blank removed or added lines within one hunk.
struct Run<'a> {
    file: &'a str,
    /// (diff index, hunk index)
    hunk: (usize, usize),
    line: usize,
    text: Vec<&'a str>,
}

fn runs<'a>(diffs: &'a [FileDiff], added: bool) -> Vec<Run<'a>> {
    let mut out = Vec::new();
    for (di, d) in diffs.iter().enumerate().filter(|(_, d)| !d.binary) {
        let file = if added { &d.path } else { d.old_path.as_ref().unwrap_or(&d.path) };
        for (hi, h) in d.hunks.iter().enumerate() {
            let (lines, start) = if added { (&h.inserted, h.new_start) } else { (&h.removed, h.old_start) };
            let mut at = 0;
            for part in lines.split(|l| l.trim().is_empty()) {
                if part.len() >= MOVE_LINES {
                    out.push(Run { file, hunk: (di, hi), line: start + at, text: part.iter().map(|l| l.trim()).collect() });
                }
                at += part.len() + 1;
            }
        }
    }
    out
}

const MOVE_LINES: usize = 3;
const MOVE_TEXT: usize = 40;
/// A line found in more places than this does not start a match.
const MOVE_COMMON: usize = 50;

/// Blocks of at least three lines removed in one place and added in another, ignoring indentation.
/// Only reported when the block was removed once and added once.
pub fn moved_blocks(diffs: &[FileDiff]) -> Vec<Moved> {
    use std::collections::{HashMap, HashSet};
    let (old, new) = (runs(diffs, false), runs(diffs, true));
    let index = |side: &[Run]| {
        let mut at: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (r, run) in side.iter().enumerate() {
            for (i, t) in run.text.iter().enumerate() {
                at.entry(t.to_string()).or_default().push((r, i));
            }
        }
        at
    };
    let (old_at, new_at) = (index(&old), index(&new));
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    let mut out = Vec::new();
    for run in &old {
        let mut i = 0;
        while i + MOVE_LINES <= run.text.len() {
            let found = new_at.get(run.text[i]).filter(|c| c.len() <= MOVE_COMMON);
            let olds = old_at.get(run.text[i]).filter(|c| c.len() <= MOVE_COMMON);
            let (Some(found), Some(olds)) = (found, olds) else {
                i += 1;
                continue;
            };
            let length = |r: usize, j: usize| run.text[i..].iter().zip(&new[r].text[j..]).take_while(|(a, b)| a == b).count();
            let best = found.iter().map(|&(r, j)| length(r, j)).max().unwrap_or(0);
            let mut at = found.iter().filter(|&&(r, j)| length(r, j) == best);
            let (first, second) = (at.next().copied(), at.next());
            let block = &run.text[i..i + best.max(1)];
            let real = block.iter().flat_map(|l| l.chars()).filter(|c| c.is_alphanumeric()).count() >= MOVE_TEXT;
            let once = || olds.iter().filter(|&&(r, j)| old[r].text[j..].starts_with(block)).count() == 1;
            match first {
                Some((r, j))
                    if best >= MOVE_LINES
                        && second.is_none()
                        && real
                        // Removed and added in one hunk is an edit in place, not a move.
                        && new[r].hunk != run.hunk
                        && (j..j + best).all(|k| !used.contains(&(r, k)))
                        && once() =>
                {
                    used.extend((j..j + best).map(|k| (r, k)));
                    out.push(Moved {
                        from_file: run.file.to_string(),
                        from_line: run.line + i,
                        to_file: new[r].file.to_string(),
                        to_line: new[r].line + j,
                        len: best,
                    });
                    i += best;
                }
                _ => i += 1,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modified_added_deleted_and_renamed() {
        let text = "\
diff --git a/src/a.ts b/src/a.ts
index 111..222 100644
--- a/src/a.ts
+++ b/src/a.ts
@@ -3 +3,2 @@ ctx
-old
+new
+new2
@@ -10,2 +10,0 @@
-x
-y
diff --git a/new file.ts b/new file.ts
new file mode 100644
--- /dev/null
+++ b/new file.ts
@@ -0,0 +1,3 @@
+a
+b
+c
diff --git a/gone.rs b/gone.rs
deleted file mode 100644
--- a/gone.rs
+++ /dev/null
@@ -1,4 +0,0 @@
-a
diff --git a/old/name.py b/new/name.py
similarity index 100%
rename from old/name.py
rename to new/name.py
";
        let d = parse_diff(text);
        assert_eq!(d.len(), 4);
        assert_eq!(d[0].path, "src/a.ts");
        assert_eq!(d[0].status, Status::Modified);
        let h: Vec<_> = d[0].hunks.iter().map(|h| (h.old_start, h.old_count, h.new_start, h.new_count, h.removed.len())).collect();
        assert_eq!(h, vec![(3, 1, 3, 2, 1), (10, 2, 10, 0, 2)]);
        assert_eq!((d[0].added, d[0].removed), (2, 3));
        assert_eq!(d[1].path, "new file.ts");
        assert_eq!(d[1].status, Status::Added);
        assert_eq!(d[2].path, "gone.rs");
        assert_eq!(d[2].status, Status::Deleted);
        assert_eq!(d[3].path, "new/name.py");
        assert_eq!(d[3].old_path.as_deref(), Some("old/name.py"));
        assert_eq!(d[3].status, Status::Renamed);
    }

    fn fmt(path: &str, old: &str, new: &str) -> bool {
        let lines = |s: &str| s.lines().map(str::to_string).collect::<Vec<_>>();
        formatting_only(&lines(old), &lines(new), path)
    }

    #[test]
    fn whitespace_rules() {
        assert!(fmt("a.ts", "if(x){go( 1,2 )}", "if (x) { go(1, 2) }"));
        assert!(fmt("a.rs", "fn f(a: u8,\n     b: u8) {}", "fn f(a: u8, b: u8) {}"));
        assert!(fmt("a.ts", "call(a, b);", "call(\n    a,\n    b\n);"));
        assert!(fmt("a.go", "x:=1", "x := 1"));
        // Words that were apart and are now one, or the other way round.
        assert!(!fmt("a.ts", "a b", "ab"));
        assert!(!fmt("a.ts", "typeof x", "typeofx"));
        // Operators that would join up.
        assert!(!fmt("a.ts", "a + +b", "a ++b"));
        // Whitespace inside a string is data; outside it is not.
        assert!(!fmt("a.ts", "say(\"a b\")", "say(\"a  b\")"));
        assert!(fmt("a.ts", "say( \"a b\" )", "say(\"a b\")"));
        assert!(!fmt("a.py", "x = f\"a\"", "x = f \"a\""));
        // A line break that can end a statement, or end a comment.
        assert!(!fmt("a.js", "return x", "return\nx"));
        assert!(!fmt("a.ts", "// note\ngo()", "// note go()"));
        // A space in a regular expression is matched.
        assert!(!fmt("a.ts", "x.match(/a b/)", "x.match(/a  b/)"));
        assert!(fmt("a.tsx", "<A  b={1}/>", "<A b={1}/>"));
        // Python: indentation is syntax, spacing inside a line is not.
        assert!(!fmt("a.py", "    save()", "save()"));
        assert!(!fmt("a.py", "    a()\n    b()", "    a()\n        b()"));
        assert!(fmt("a.py", "    x=f( 1 )", "    x = f(1)"));
        assert!(fmt("a.py", "x = 1  ", "x = 1"));
        assert!(!fmt("a.yaml", "  key: a", "    key: a"));
        assert!(!fmt("a.yaml", "key:a", "key: a"));
        // A CSS space selects descendants; a JSX space is text on the page.
        assert!(!fmt("a.css", "a .b {}", "a.b {}"));
        assert!(fmt("a.css", "a{color:red}", "a { color: red }"));
        assert!(!fmt("a.tsx", "<b>hi </b>", "<b>hi</b>"));
        assert!(!fmt("a.tsx", "<i>a</i> <i>b</i>", "<i>a</i>\n<i>b</i>"));
    }

    fn moved_in(diff: &str) -> Vec<Moved> {
        moved_blocks(&parse_diff(diff))
    }

    const BLOCK: [&str; 3] = ["const subtotal = sumOfLines(order.lines);", "const discount = discountFor(order.customer);", "return subtotal - discount;"];

    #[test]
    fn finds_moved_blocks() {
        let gone: String = BLOCK.iter().map(|l| format!("-  {l}\n")).collect();
        let came: String = BLOCK.iter().map(|l| format!("+      {l}\n")).collect();
        let from = format!("diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -4,3 +3,0 @@\n{gone}");
        let to = format!("diff --git a/b.ts b/b.ts\n--- a/b.ts\n+++ b/b.ts\n@@ -9,0 +10,3 @@\n{came}");
        let found = moved_in(&format!("{from}{to}"));
        assert_eq!(found, vec![Moved { from_file: "a.ts".into(), from_line: 4, to_file: "b.ts".into(), to_line: 10, len: 3 }]);
        // Added in two places: which one it went to is a guess.
        let twice = format!("{from}{to}{}", to.replace("b.ts", "c.ts"));
        assert_eq!(moved_in(&twice), vec![]);
        // Removed from two places: so is where it came from.
        assert_eq!(moved_in(&format!("{from}{}{to}", from.replace("a.ts", "c.ts"))), vec![]);
        // Re-indented where it was is not a move.
        let inplace = format!("diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -4,3 +4,3 @@\n{gone}{came}");
        assert_eq!(moved_in(&inplace), vec![]);
        // Too little text to say anything about.
        assert_eq!(moved_in("diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1,3 +0,0 @@\n-{\n-  x();\n-}\n@@ -9,0 +7,3 @@\n+{\n+  x();\n+}\n"), vec![]);
    }
}
