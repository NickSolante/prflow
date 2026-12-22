#!/usr/bin/env python3
"""Rebuild docs/demo/index.html, the live demo: prflow's report for vitejs/vite#24107
(Vite is MIT licensed), with the pull request's description, linked issue and review
state shown as the VS Code extension shows them.

Run from the repository root after `cargo build --release`. Needs git and gh. Vite is
cloned under /tmp/prflow-demo, so no path from your machine ends up in the page.
"""
import json, os, subprocess

PR, SHA, REPO = 24107, "40475e51e", "vitejs/vite"
WORK = "/tmp/prflow-demo"
OUT = "docs/demo/index.html"


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


os.makedirs(WORK, exist_ok=True)
vite = f"{WORK}/vite"
if not os.path.isdir(vite):
    run("git", "clone", "-q", f"https://github.com/{REPO}", vite)
report = run("./target/release/prflow", "-C", vite, "--base", f"{SHA}^", "--head", SHA, "--editor", "none", "--format", "html")

pr = json.loads(run("gh", "api", "-H", "Accept: application/vnd.github.html+json", f"repos/{REPO}/pulls/{PR}"))
info = json.loads(run("gh", "pr", "view", str(PR), "-R", REPO, "--json", "closingIssuesReferences,reviewDecision"))
issues = []
for i in info["closingIssuesReferences"]:
    issue = json.loads(run("gh", "issue", "view", str(i["number"]), "-R", REPO, "--json", "title,state,url"))
    issues.append({"number": i["number"], **issue})

host = {
    "prUrl": pr["html_url"],
    "checks": "SUCCESS",
    "decision": info["reviewDecision"],
    "description": {"title": pr["title"], "author": pr["user"]["login"], "at": pr["created_at"], "body": pr["body"] or "", "html": pr["body_html"] or ""},
    "discussion": [],
    "ci": {"issues": issues},
}
banner = (
    '<div style="background:#fff8c5;color:#1f2328;border-bottom:1px solid #d4a72c;padding:.6rem 1rem;'
    'font:14px/1.5 -apple-system,BlinkMacSystemFont,Segoe UI,sans-serif;text-align:center">'
    f'Live demo of <a href="https://github.com/NickSolante/prflow"><b>prflow</b></a>: its report for '
    f'<a href="{pr["html_url"]}">{REPO}#{PR}</a>, &ldquo;{pr["title"]}&rdquo;. '
    'Click any symbol to see its code, or open a diagram in Full window. '
    'Vite is MIT licensed; the code shown is theirs.</div>'
)
# Open on the new helper at the heart of the change, so the code panel isn't empty on arrival.
pick = ("addEventListener('load',()=>setTimeout(()=>{const r=document.querySelector('.row[data-key=\"f0:1\"]');"
        "if(r){r.click();scrollTo(0,0)}}))")
stub = "<script>window.__prflowHost=" + json.dumps(host).replace("</", "<\\/") + ";" + pick + "</script>"
report = report.replace("<body>", "<body>" + banner, 1)
i = report.index('<script type="module">')
with open(OUT, "w") as f:
    f.write(report[:i] + stub + report[i:])
print(f"wrote {OUT}")
