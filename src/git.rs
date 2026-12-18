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
                cur.hunks.push(Hunk { old_start: os, removed: Vec::new(), new_start: ns, new_count: nc, old_count: oc, blank_new: Vec::new(), old_nonblank: 0 });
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
}
