//! End-to-end tests. Each case under tests/fixtures has a `before` and an `after` tree.
//! They are committed in that order to a scratch repository, prflow is run on the pair,
//! and a plain-text digest of the report is compared with `expected.txt`.
//!
//! After an intended change in behaviour, regenerate the digests and review the diff:
//!
//!     PRFLOW_BLESS=1 cargo test --test fixtures

use serde_json::Value;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.email=test@example.com", "-c", "user.name=test", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("git is required to run these tests");
    assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn symbol(s: &Value) -> String {
    let mut out = format!("{} [{} {}] +{} -{}", text(&s["name"]), text(&s["kind"]), text(&s["status"]), s["added"], s["removed"]);
    if s["callers_total"].as_u64().unwrap_or(0) > 0 {
        let names: Vec<&str> = s["callers"].as_array().map(|a| a.iter().map(|c| text(&c["name"])).collect()).unwrap_or_default();
        let _ = write!(out, " outside: {}", names.join(", "));
    }
    if let Some(sig) = s.get("signature") {
        let _ = write!(out, " signature: {} => {}", text(&sig["before"]), text(&sig["after"]));
    }
    if s["formatting_only"].as_bool() == Some(true) {
        out.push_str(" formatting only");
    }
    for l in s["removed_links"].as_array().into_iter().flatten() {
        let _ = write!(out, " no longer {} {} ({}:{}, was line {})", if l["call"].as_bool() == Some(true) { "calls" } else { "uses" }, text(&l["name"]), text(&l["file"]), l["line"], l["was_line"]);
    }
    for f in s["flags"].as_array().into_iter().flatten() {
        let _ = write!(out, " {}: {}", text(&f["level"]), text(&f["text"]));
    }
    out
}

/// The parts of a report that should only change on purpose.
fn digest(report: &Value) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "links: {}", text(&report["resolution"]));
    for (i, f) in report["flows"].as_array().into_iter().flatten().enumerate() {
        let syms = f["symbols"].as_array().unwrap();
        let _ = writeln!(o, "\nflow {}: {}", i + 1, text(&f["title"]));
        for (n, s) in syms.iter().enumerate() {
            let _ = writeln!(o, "  {}. {}", n + 1, symbol(s));
        }
        for e in f["edges"].as_array().into_iter().flatten() {
            let name = |k: &str| text(&syms[e[k].as_u64().unwrap() as usize]["name"]);
            let lines: Vec<String> = e["lines"].as_array().unwrap().iter().map(|l| l.to_string()).collect();
            let via = e.get("via").map(|v| format!(" via {}", text(v))).unwrap_or_default();
            let kind = if e["call"].as_bool().unwrap() { "calls" } else { "uses" };
            let _ = writeln!(o, "  {} {kind} {}{via} at {}", name("from"), name("to"), lines.join(","));
        }
        for s in f["sequences"].as_array().into_iter().flatten() {
            let _ = writeln!(o, "  sequence from {}:", text(&s["entry"]));
            for line in text(&s["mermaid"]).lines().skip(1) {
                let _ = writeln!(o, "    {}", line.trim_end());
            }
        }
        for t in f["tests"].as_array().into_iter().flatten() {
            let _ = writeln!(o, "  test: {}", text(t));
        }
        for t in f["run_tests"].as_array().into_iter().flatten() {
            let _ = writeln!(o, "  run: {}", text(t));
        }
    }
    // Moved blocks, from both ends, once each however many symbols show them.
    let mut moved = std::collections::BTreeSet::new();
    let flows = report["flows"].as_array().into_iter().flatten().filter_map(|f| f["symbols"].as_array());
    for s in flows.chain(report["isolated"].as_array()).chain(report["tests"].as_array()).flatten() {
        let file = text(&s["file"]);
        for m in s["code"]["moved_from"].as_array().into_iter().flatten() {
            moved.insert(format!("{file}:{} moved from {}:{}, {} lines", m["line"], text(&m["file"]), m["from_line"], m["count"]));
        }
        for b in s["code"]["removed"].as_array().into_iter().flatten() {
            for m in b["moved_to"].as_array().into_iter().flatten() {
                moved.insert(format!("in {file}: removed lines moved to {}:{}, {} lines", text(&m["file"]), m["line"], m["count"]));
            }
        }
    }
    if !moved.is_empty() {
        let _ = writeln!(o, "\nmoved blocks:");
        for m in moved {
            let _ = writeln!(o, "  {m}");
        }
    }
    for (title, key) in [("isolated", "isolated"), ("tests", "tests")] {
        let rows = report[key].as_array().unwrap();
        if !rows.is_empty() {
            let _ = writeln!(o, "\n{title}:");
            for s in rows {
                let _ = writeln!(o, "  {}", symbol(s));
            }
        }
    }
    let run = report["isolated_run_tests"].as_array().unwrap();
    if !run.is_empty() {
        let _ = writeln!(o, "\ntests to run for isolated changes:");
        for t in run {
            let _ = writeln!(o, "  {}", text(t));
        }
    }
    let removed = report["deleted"].as_array().unwrap();
    if !removed.is_empty() {
        let _ = writeln!(o, "\nremoved:");
        for d in removed {
            let note = match (d.get("moved_to"), d["mentions_total"].as_u64().unwrap_or(0)) {
                (Some(to), _) => format!("moved to {}", text(to)),
                (None, 0) => "no mentions".to_string(),
                (None, _) => {
                    let at: Vec<String> = d["mentions"].as_array().unwrap().iter().map(|m| format!("{}:{}", text(&m["file"]), m["line"])).collect();
                    format!("still mentioned at {}", at.join(", "))
                }
            };
            let code = d["code"].as_array().map_or(0, |c| c.len());
            let _ = writeln!(o, "  {} [{}] {note}, {code} lines of code", text(&d["name"]), text(&d["kind"]));
        }
    }
    let unlinked = report["unlinked_requests"].as_array().unwrap();
    if !unlinked.is_empty() {
        let _ = writeln!(o, "\nunlinked requests:");
        for u in unlinked {
            let path = if text(&u["path"]).is_empty() { "(runtime URL)" } else { text(&u["path"]) };
            let _ = writeln!(o, "  {} {path} in {}: {}", text(&u["method"]), text(&u["symbol"]), text(&u["reason"]));
        }
    }
    let other = report["other_files"].as_array().unwrap();
    if !other.is_empty() {
        let _ = writeln!(o, "\nother files:");
        for f in other {
            let code = f["removed_code"].as_array().map_or(0, |c| c.len());
            let _ = writeln!(o, "  {} ({}) -{}, {code} lines of code", text(&f["path"]), text(&f["note"]), f["removed"]);
        }
    }
    o
}

fn check(case: &str) {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(case);
    let repo = std::env::temp_dir().join(format!("prflow-test-{case}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet", "--initial-branch=main"]);
    copy_tree(&fixture.join("before"), &repo);
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "--quiet", "--message", "before"]);
    for entry in fs::read_dir(&repo).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != ".git" {
            if entry.file_type().unwrap().is_dir() { fs::remove_dir_all(entry.path()).unwrap() } else { fs::remove_file(entry.path()).unwrap() }
        }
    }
    copy_tree(&fixture.join("after"), &repo);
    // Copying keeps modified times on Windows, so git would take a file of the same size for unchanged. Make it read them all.
    fs::remove_file(repo.join(".git/index")).unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "--quiet", "--message", "after"]);

    let out = Command::new(env!("CARGO_BIN_EXE_prflow"))
        .arg("-C")
        .arg(&repo)
        .args(["--base", "HEAD~1", "--head", "HEAD", "--format", "json"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&repo);
    assert!(out.status.success(), "prflow failed: {}", String::from_utf8_lossy(&out.stderr));
    let report: Value = serde_json::from_slice(&out.stdout).expect("prflow should print JSON");
    // The "before" commit is the only history: one commit, by one person, for each file the change modifies.
    for (file, h) in report["history"].as_object().into_iter().flatten() {
        assert_eq!((h["commits"].as_u64(), h["authors"].as_u64()), (Some(1), Some(1)), "history of {file}");
    }
    let actual = digest(&report);

    let expected_path = fixture.join("expected.txt");
    if std::env::var_os("PRFLOW_BLESS").is_some() {
        fs::write(&expected_path, &actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&expected_path).unwrap_or_default();
    assert!(
        expected == actual,
        "report for `{case}` changed.\n--- expected\n{expected}\n--- actual\n{actual}\nIf this is intended, run: PRFLOW_BLESS=1 cargo test --test fixtures"
    );
}

#[test]
fn ts_flow() {
    check("ts-flow");
}

#[test]
fn ts_removed() {
    check("ts-removed");
}

#[test]
fn ts_links_and_flags() {
    check("ts-links-and-flags");
}

#[test]
fn rust_basic() {
    check("rust-basic");
}

#[test]
fn python_basic() {
    check("python-basic");
}

#[test]
fn go_basic() {
    check("go-basic");
}

#[test]
fn java_basic() {
    check("java-basic");
}

#[test]
fn csharp_basic() {
    check("csharp-basic");
}

#[test]
fn http_spring() {
    check("http-spring");
}

#[test]
fn http_aspnet() {
    check("http-aspnet");
}

#[test]
fn http_express() {
    check("http-express");
}

#[test]
fn http_nextjs() {
    check("http-nextjs");
}

#[test]
fn http_fastapi() {
    check("http-fastapi");
}

#[test]
fn http_go() {
    check("http-go");
}

#[test]
fn http_openapi() {
    check("http-openapi");
}

#[test]
fn yaml_config() {
    check("yaml-config");
}

#[test]
fn terraform() {
    check("terraform");
}

#[test]
fn formatting_only() {
    check("formatting-only");
}

#[test]
fn moved_block() {
    check("moved-block");
}

#[test]
fn removed_link() {
    check("removed-link");
}
