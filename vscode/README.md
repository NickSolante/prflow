# PR Flow for VS Code

Runs prflow on a pull request and shows the interactive report inside VS Code.

## Use

1. Open a repository whose `origin` remote is on GitHub or GitLab.
2. Click the **PR Flow** icon in the activity bar. The sidebar groups pull requests into the one for your current branch, your own (in **Ready for review** and **Drafts** folders, each showing whether it is approved (green ✓), has changes requested (red ✕) or is waiting for review (yellow clock), and how its checks stand), those awaiting your review, and those you have already reviewed. The buttons at its top switch to all open pull requests, analyse the current branch's working tree, or refresh. The icon carries a count of the pull requests awaiting your review, checked every five minutes while the window is in use, and a pull request that has new commits since you last opened its report here is marked "new commits".
3. Click a pull request. It is compared against the branch it wants to merge into.

The report opens in a panel. The bar at its top shows the target branch; choose another from the dropdown to re-run against that branch instead. Clicking a line number or "Open in editor" opens that file beside it.

The same action is on the status bar (bottom right), at the top right of an open editor, and in the Command Palette as **PR Flow: Show flow for a PR awaiting my review**.

**PR Flow: Show flow for the current branch** does the same for your working tree, uncommitted changes included.

The first run asks you to sign in (see [Code hosts](#code-hosts)). The extension fetches the PR's two branches from `origin` before analysing. It never checks anything out or changes your working tree unless you ask it to switch to a pull request's branch (see below), which it confirms first and can undo.

## Code hosts

| | GitHub.com | GitHub Enterprise | GitLab |
|---|---|---|---|
| Sign in | VS Code's GitHub sign-in | VS Code's sign-in when `github-enterprise.uris` names one host, otherwise an access token (`repo` scope) | An access token (`api` scope) |
| Comments, replies, reviews, resolving | Yes | Yes | Yes |
| Viewed marks kept in step | Yes | Yes | No. GitLab keeps them in the browser, so ticks stay in VS Code |
| Failing checks | With the lines they point at | With the lines they point at | Which jobs failed |
| Comments while viewing one commit | Yes | Yes | No, choose all commits first |

Access tokens are kept in your system's keychain by VS Code and sent only to the host they are for.

A host is recognised by its name (`github.com`, `*.ghe.com`, or a name with `github` or `gitlab` in it). For any other, say what it runs in settings: `"prflow.hosts": { "git.yourcompany.com": "gitlab" }`.

On GitLab a review is saved as draft comments, then your verdict is given, then the drafts are published together. If you already have unpublished drafts on the merge request, the extension asks you to deal with those first, because publishing would send them too. "Awaiting my review" lists merge requests where you are a reviewer.

GitLab installed under a path (`https://example.com/gitlab/`), Bitbucket and Azure DevOps are not supported.

## Working through a report

- **Tick symbols off** with the box beside each one, or press `x`. Progress is kept per pull request or branch. A tick is dropped if that symbol's code changes later, so new commits bring it back.
- **Keys:** `j` and `k` move through the symbols, `n` jumps to the next unreviewed one, `x` marks the current one, `b` goes back, `]` and `[` step between the changes in the open symbol.
- **Large symbols** open at their first change. Unchanged stretches longer than a few lines fold into a row: click the count to open it all, **↓ 20** to continue after the change above, or **↑ 20** to go back from the change below. A symbol with several changes has a bar above its code to step between them.
- **Back.** After following a name out of the code panel (a Calls or Called by link, or a name at the end of a line), **← name** in the code panel returns to where you were. Each symbol's code reopens scrolled where you left it.
- **Open on GitHub** (or GitLab) at the top opens the pull request in your browser.
- **Open diff** in the code panel opens VS Code's side-by-side diff of that file, at that symbol. On lines the pull request changed, press **+** there to comment: **Add to review** puts it with the ones in the report, **Post now** posts it. Open conversations show there too, with **Reply** and **Resolve**.
- **Copy summary as Markdown** in the top bar puts the report on the clipboard, for a pull request description or comment.
- **Hide reviewed** leaves only what you have not ticked, which after new commits is exactly what changed since your last look. Those symbols are also marked "changed since your review".
- **Filter** by name or file with the box at the top (`/` jumps to it), and hide the unchanged context symbols.
- **Comment** on lines the pull request changed: hover a line in the code panel and press **+**; Shift-click another **+** to cover several lines. A box opens under the line with three choices:
  - **Add to review** keeps the comment with your others. Nothing is posted yet, and it survives closing the report.
  - **Post now** posts that one comment straight away.
  - **Suggest a change** puts the covered lines into a suggestion block, which the author can accept with one click.
- **Your review**, near the top of the report, stays folded until a comment is waiting. It lists the comments waiting, each with **Edit** and **Remove**, and has **Submit comments**, **Approve** and **Request changes**. Submitting posts everything at once, as one review with one notification.
- **Existing conversations** on the pull request appear under the lines they are about, with **Reply** and **Resolve conversation**. Resolved ones are folded, and symbols show how many are still open.
- **Description and comments.** A fold near the top holds the pull request's description, its general comments and each reviewer's verdict, with a box to add a comment on the pull request as a whole. Markdown is shown as GitHub renders it (headings, tables, code, task lists, images, links), filtered again in the report so nothing in it can run or act for you. Line conversations under the code are rendered the same way. **Full window** on that fold opens the description and comments across the whole window, at a comfortable reading width, with the comment box still there.
- **Viewed on GitHub.** When every changed symbol in a file is ticked, the file is marked Viewed on GitHub; unticking one clears it. It works the other way too: files marked Viewed on GitHub arrive ticked, and marking or clearing one there while the report is open ticks or unticks its symbols when you come back to the report (or within 90 seconds while it is showing). This applies while the whole pull request is shown against its own target. Files with no symbols, such as JSON or Markdown, and files where only imports changed have nothing to tick, so they are never marked. Each update is logged in the PR Flow output. Ticks you made before this version are sent the next time you change a tick in that file.
- **Show only changes since my review** in the top bar appears when the pull request has moved on since the last review you submitted. It narrows the report to what changed after that review; **Open diff** then compares with the commit you reviewed. Ticks in this view are kept apart from the whole pull request's. If the branch was rewritten since your review the bar says so, because the comparison can then include changes that came in from the target branch.
- **Tests to run.** Each flow lists the test files that refer directly to its changed code, whether or not the pull request changed them, with **Run** and **Copy command**. Click a test file's name to open it beside the report, at the line where it first refers to the change. The command is worked out per file: Jest, Vitest or Mocha from the nearest `package.json` (through pnpm, yarn or npx), `pytest`, `go test` or `cargo test`. Set `prflow.testCommand` if your project needs something else, such as a separate config for end-to-end tests. Running asks first when the pull request's code is not what you have checked out.
- **Checks and review state** are shown in the header, with a link to the checks. When checks fail, the header also lists them and the lines they point at (a failing test, a lint warning). A problem in code the report shows appears under its line in the code panel, and its row says **fails in CI**.
- **Linked issues.** An issue the pull request closes is shown in the header with its title.
- **File history.** The code panel says how often the file changed in the year before the pull request, and by whom.
- **New commits.** While a report is open the extension looks every 90 seconds for new commits on the pull request and offers to reload.
- **Show in PR Flow.** Right-click in the editor to jump from a line to its symbol in the open report.
- Nothing is posted when your copy of the code differs from the pull request, because line numbers could then mean different lines there. You get the reason, and a link to the pull request.
- **Commits** in the top bar shows one commit at a time against its parent. Links in that view are matched by name.
- **Ticket.** An issue key in the branch name or the pull request title, such as `ABC-123`, is shown in the header as a link. Where it links to is worked out from, in order: the `prflow.ticketUrl` setting, the repository's autolinks (GitHub only), and a tracker link found in the pull request description or recent commit messages (remembered for next time). If none of those gives an answer the key is shown without a link.
- **Dependencies** can be drawn as the whole flow, around the selected symbol, or as one box per file. Clicking a file box shows that file's symbols and what touches them.
- **Full window** beside a diagram's tabs opens it across the whole window. Drag or scroll to move around, pinch or Ctrl/⌘-scroll to zoom (or **−**, **+**, and **Fit** to see all of it). Selecting a box or arrow there closes it and shows the code.
- **Fold a flow** by clicking its heading.

## Exact links

When you are on the pull request's branch (or you run it on the current branch), the extension analyses your files on disk and asks the editor's language server where each relevant identifier is defined and what refers to each changed symbol, and gives the answers to prflow. Links are then exact, with no index to build. The report header says "resolved by the editor's language server".

- It covers languages that have a language server running in VS Code. TypeScript and JavaScript are built in.
- A call through an interface or abstract method also links to its implementations (up to six), found by the language server.
- Unsaved edits are seen by the language server but not by prflow, so save first.
- Lookups stop after `prflow.lookupBudgetSeconds` (default 20); anything not answered by then is left unlinked.
- The report appears first with links matched by name, then switches to exact links a moment later, at the same place and with your ticks. If you are writing a comment or have a diagram open full-window, it waits for you to click **Show them**.
- **View → Output → PR Flow** logs how long each step took, prflow's own stages included.
- For a pull request you have not checked out, references are matched by name, or by a SCIP index if `prflow.scipIndex` is set.

### Switching to a pull request's branch

Exact links need the pull request's code on disk. A report for a pull request you are not on has a **Switch to `branch`** button at the top, and each pull request in the sidebar has a branch icon (also on its right-click menu) that does the same and then opens the report. After you confirm, the extension:

1. stashes your uncommitted changes as `prflow: before reviewing #N`, if you have any;
2. checks out the pull request's branch by name, so you can run, commit and push there: it creates a local branch tracking `origin` if you have none, fast-forwards yours if it is only behind, and leaves it alone if it has commits of its own (the dialog says which). A pull request from a fork has no branch here, so its commit is checked out without one;
3. re-runs the report with the editor resolving references.

**Return to `your-branch`** at the top of the report switches back and restores the stash.

It refuses to switch while files are unsaved or a merge or rebase is in progress, and refuses to return while there are uncommitted changes. If the lockfile differs it warns that links may be off until you install dependencies. If VS Code is closed mid-review, it offers the way back the next time the window opens; the stash is also findable by name in `git stash list`.

## If it feels slow

Open **View → Output** and choose **PR Flow** from the dropdown. Each step (listing pull requests, `git fetch`, running prflow) is logged with how long it took.

## Requirements

- `git` on the PATH, and a repository whose `origin` remote is on GitHub.com, GitHub Enterprise or GitLab.
- A sign-in or access token for that host. The extension asks on first use.
- The `prflow` binary. A `.vsix` built with `package.sh` (below) has one bundled, so nothing else needs installing. Otherwise install it with `cargo install --path .` in the repository root; the extension looks in `~/.cargo/bin`, then the PATH. `prflow.path` overrides all of these.

## Settings

| Setting | Meaning |
|---|---|
| `prflow.hosts` | What a self-managed host runs, `github` or `gitlab`, when its name doesn't say |
| `prflow.path` | Path to the prflow binary |
| `prflow.hops` | Unchanged symbols allowed between two changed ones (default 1) |
| `prflow.exactReferences` | Use the editor's language server for exact links when possible (default on) |
| `prflow.lookupBudgetSeconds` | Longest time to spend on those lookups (default 20) |
| `prflow.scipIndex` | For pull requests not checked out: `auto` to build a SCIP index (slow), or a path to one |
| `prflow.testCommand` | Command that runs a set of test files, with `{files}` where the paths go, from the repository root. Empty means work it out per file |
| `prflow.ticketUrl` | Link template for the ticket key, with `{key}`. Usually worked out automatically |
| `prflow.alwaysAskBase` | Ask for the target branch before every run (default off) |

## Build and share

To make a `.vsix` that works on its own:

```sh
./package.sh
```

This builds prflow for the machine you run it on, bundles it, and writes `prflow-<platform>-<version>.vsix`. Anyone on the same kind of machine (for example another Apple Silicon Mac) can install that one file and needs neither Rust nor a separate prflow install:

```sh
code --install-extension prflow-darwin-arm64-0.15.0.vsix
```

Ready-made `.vsix` files for Apple Silicon and Intel Macs, Linux and Windows are on the GitHub releases page.

The macOS binaries are not notarised, so macOS may refuse to run the bundled binary. The error message gives the fix, which is to run this once:

```sh
xattr -dr com.apple.quarantine ~/.vscode/extensions/*prflow*/bin
```

A bundled binary takes priority over one in `~/.cargo/bin`. While developing prflow itself, set `prflow.path` to your own build, or install a `.vsix` packaged without a `bin` folder (`npx @vscode/vsce package --allow-missing-repository`).

## Status

PR Flow is a personal project in daily use: it reviews real pull requests on a TypeScript monorepo, on an Apple Silicon Mac. Ready-made builds cover Apple Silicon and Intel Macs, Linux and Windows; the Windows and ARM Linux ones have not been used by a person yet.

The parts that write for you (submitting reviews, replying to and resolving conversations, Viewed marks) have been checked mostly against a stand-in for GitHub, and on GitLab and GitHub Enterprise only against one, so treat them with a little care: if something looks off, the pull request in the browser is the source of truth. Found a bug or have an idea? [Open an issue](https://github.com/NickSolante/prflow/issues). The [main README](https://github.com/NickSolante/prflow#status) has the full picture.

Diagrams are drawn with Mermaid, which is bundled; see `THIRD-PARTY-NOTICES.md`.

## Limits

- Line links open the file from your checked-out branch. If that differs from the PR's branch, the line numbers can be off.
