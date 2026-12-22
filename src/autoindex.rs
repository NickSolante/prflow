//! `--scip auto`: build a SCIP index for the analysed revision and cache it per commit.

use crate::git::run_git;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn indexer(dir: &Path, out: &Path) -> Result<Command> {
    let has = |f: &str| dir.join(f).exists();
    let package_json = std::fs::read_to_string(dir.join("package.json")).unwrap_or_default();
    if has("pnpm-workspace.yaml") || has("tsconfig.json") || has("package.json") {
        let mut c = Command::new(if cfg!(windows) { "npx.cmd" } else { "npx" });
        c.args(["--yes", "@sourcegraph/scip-typescript", "index"]);
        if has("pnpm-workspace.yaml") {
            c.arg("--pnpm-workspaces");
        } else if package_json.contains("\"workspaces\"") && has("yarn.lock") {
            c.arg("--yarn-workspaces");
        } else if !has("tsconfig.json") {
            c.arg("--infer-tsconfig");
        }
        c.arg("--output").arg(out);
        return Ok(c);
    }
    if has("Cargo.toml") {
        let mut c = Command::new("rust-analyzer");
        c.args(["scip", "."]).arg("--output").arg(out);
        return Ok(c);
    }
    bail!("no indexer known for this repository (looked for package.json, tsconfig.json, Cargo.toml)")
}

/// Dependencies are not part of a fresh worktree, so borrow them from the main checkout.
fn link_node_modules(from: &Path, to: &Path, rel: &Path, depth: usize) {
    let Ok(entries) = std::fs::read_dir(from.join(rel)) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name_str = name.to_string_lossy();
        if !e.file_type().is_ok_and(|t| t.is_dir()) || name_str.starts_with('.') {
            continue;
        }
        let child = rel.join(&name);
        if name_str == "node_modules" {
            let target = to.join(&child);
            if to.join(rel).is_dir() && !target.exists() {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(from.join(&child), &target);
            }
        } else if depth > 0 {
            link_node_modules(from, to, &child, depth - 1);
        }
    }
}

/// Path of a SCIP index for `head` (or the working tree), building it if needed.
pub fn ensure(root: &Path, head: Option<&str>) -> Result<PathBuf> {
    let sha = run_git(root, &["rev-parse", head.unwrap_or("HEAD")])?.trim().to_string();
    let head_sha = run_git(root, &["rev-parse", "HEAD"])?.trim().to_string();
    let dirty = !run_git(root, &["status", "--porcelain", "--untracked-files=no"])?.trim().is_empty();
    let common = run_git(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let cache = PathBuf::from(common.trim()).join("prflow");
    std::fs::create_dir_all(&cache).with_context(|| format!("cannot create {}", cache.display()))?;

    // The working tree with uncommitted changes has no stable key, so it is never reused.
    let use_tree = head.is_none() && dirty;
    let out = if use_tree { cache.join("worktree.scip") } else { cache.join(format!("{sha}.scip")) };
    if !use_tree && out.exists() {
        eprintln!("prflow: using cached index for {}", &sha[..12.min(sha.len())]);
        return Ok(out);
    }

    let in_place = head.is_none() || (sha == head_sha && !dirty);
    let worktree = cache.join(format!("wt-{}", &sha[..12.min(sha.len())]));
    let dir = if in_place {
        root.to_path_buf()
    } else {
        let wt = worktree.to_string_lossy().into_owned();
        let _ = run_git(root, &["worktree", "remove", "--force", &wt]);
        run_git(root, &["worktree", "add", "--detach", "--quiet", &wt, &sha])
            .context("cannot create a temporary worktree for indexing")?;
        link_node_modules(root, &worktree, Path::new(""), 4);
        worktree.clone()
    };

    eprintln!("prflow: building SCIP index for {} (cached afterwards)...", &sha[..12.min(sha.len())]);
    let mut partial = false;
    let result = indexer(&dir, &out).and_then(|mut cmd| {
        let output = cmd
            .current_dir(&dir)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
        let log = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        // Some indexers report a failed project and still exit successfully.
        partial = log.contains("unexpected error") || log.contains("error indexing");
        if partial || !output.status.success() {
            eprint!("{log}");
        }
        if !output.status.success() || !out.exists() {
            let _ = std::fs::remove_file(&out);
            bail!("the indexer failed ({})", output.status);
        }
        Ok(())
    });
    if !in_place {
        let _ = run_git(root, &["worktree", "remove", "--force", &worktree.to_string_lossy()]);
    }
    result?;
    if partial {
        // Usable for this run, but never reused: part of the repository is missing from it.
        let once = cache.join("partial.scip");
        std::fs::rename(&out, &once).with_context(|| format!("cannot move {}", out.display()))?;
        eprintln!("warning: the indexer failed on part of the repository; using an incomplete index for this run and not caching it");
        return Ok(once);
    }
    Ok(out)
}
