# Changelog

Each release's notes on GitHub are its section here. Add a section for the new version before tagging it; the release fails without one.

## 0.15.0

- **GitLab and GitHub Enterprise.** The extension works with GitLab.com, self-managed GitLab, GHE.com and GitHub Enterprise Server as it does with GitHub.com: listing, reports, comments, replies, resolving and reviews. For a host whose name doesn't say what it runs, set `prflow.hosts`. The extension's README lists what differs. Posting to these has only been tested against stand-ins, so check your first review in the browser.
- **Comment in VS Code's diff editor.** After **Open diff**, press **+** on a changed line. **Add to review** puts the comment with the others in the report; **Post now** posts it. Open conversations show there with **Reply** and **Resolve**.
- **Less noise.** Symbols that were only reformatted are marked **formatting only** and can be hidden. Moved blocks say where they came from or went. Where a line was edited, the changed words are highlighted.
- **Calls that were removed.** When a function no longer calls one it used to, and both still exist, the report says so and draws the lost call in red.
- **Java and C#**, including Spring and ASP.NET Core routes, so a request in the frontend links to its handler.
- **Windows (x64) and ARM Linux builds.**

Fixed:

- **Open diff** on a file the pull request added shows the pull request's version when you are on another branch.

## 0.14.0

- **YAML files are read.** A change to a GitHub workflow, docker-compose file, Kubernetes manifest or other YAML config now names the key it is in, such as `jobs.test`, `services.api` or `Deployment/api.spec`. Before, it only showed line counts under Other files. A key that was removed is listed under Removed symbols with its old lines. Lockfiles (`pnpm-lock.yaml`) still go under Other files.
- **Terraform files are read.** Each block in a `.tf` file is a change of its own, named the way Terraform refers to it: `aws_s3_bucket.logs`, `var.region`, `module.vpc`, `local.name`. References such as `local.name` or `aws_s3_bucket.logs.arn` link blocks into flows, so a changed variable sits with the resources that use it. Links stay within a folder, as Terraform modules do. prflow does not check that Terraform is valid; use `terraform validate` for that.

## 0.13.1

In the report:

- Every row under **Other files** has **Open diff**, which opens that file in VS Code's diff view at its first change. For a deleted file it is **Open old file**.
- A file that only lost lines, such as one marked "code removed, no remaining symbol touched", folds open to show what was removed, as deleted files do.

Fixed:

- Opening the removed code of a symbol or file no longer squeezes the other columns of its table. The code opens in a full-width row underneath, and long names wrap after a dot.

## 0.13.0

In the report:

- **What CI found.** When checks fail, the header lists the failing checks and the lines they point at, such as a failing test or a lint warning. A problem in code the report shows opens there, and appears under its line in the code panel and as **fails in CI** on the symbol's row. The same failure from several jobs of a test matrix shows once.
- **Linked issues.** An issue the pull request closes shows in the header with its title. Nothing shows when there is none.
- **File history.** The code panel says how often the symbol's file changed in the year before the pull request, by how many people, and when last, so code that changes a lot stands out. This comes from git, so it is in the command-line report too.
- **Removed code you can read.** Each removed symbol and each deleted file folds open to show its old code in red, as GitHub does. Before, they were listed by name only.

Fixed:

- A removed line of top-level code, such as an `export * from` line, now counts in the file's top-level row, so its numbers match GitHub's.

## 0.12.5

In the sidebar:

- Your own pull requests show how their review and checks stand: approved (green ✓), changes requested (red ✕) or waiting for review (yellow clock), and whether checks pass, fail or are still running. In a repository that does not require reviews, the reviewers' own latest reviews decide it. Hover for who approved or asked for changes.
- When one of your pull requests is approved or has changes requested, a notification says so, with **Open on GitHub** (to merge it there) and **Show flow**. The sidebar marks it with ● until you open its report. Checks run every 5 minutes while VS Code is in use; a pull request seen for the first time is only recorded, so nothing is announced on install.
- An approved pull request has a GitHub icon to open it, and every pull request has **Open on GitHub** on its right-click menu.

In the report:

- Viewed marks made or cleared on GitHub while a report is open come across: marking a file Viewed there ticks its symbols here, and clearing it unticks them. The report checks when you come back to it, and every 90 seconds while it is showing.
- The first flow starts higher up the page. **Your review** stays folded until a comment is waiting, the keyboard shortcuts fold into one line, and the tests for the whole change show as a count you can open.
- The code panel shows the code sooner. Code outside the pull request that uses the symbol is folded into one line, **Used in N places outside this PR**. If you open it, it stays open as you move between symbols.
- Each flow has a single **Sequences** tab with a picker, so the tabs fit on one line however many sequences there are.
- Symbol rows say what needs checking (**no test**, **callers not updated**) in place of "1 to check". Uses outside the pull request are shown in grey, since they are context, not a warning.

Fixed:

- Lists in the description no longer break into columns in **Full window**.
- When the window is narrow, the numbered circles no longer draw over the code panel.
- A short fold of unchanged lines no longer reads "null 8 unchanged lines null".

## 0.12.4

Reading a large change:

- Long unchanged stretches inside a symbol fold away, keeping three lines around each change. Open a fold whole, or 20 lines at a time: ↓ continues after the change above, ↑ goes back from the change below.
- A symbol with several changes has a bar above its code to step between them (`]` next, `[` previous), with "change 2 of 5".
- A symbol's code opens at its first change, or where you left it.
- Following a name out of the code panel adds a Back button (`b`) that returns to where you were.

In the sidebar:

- **My pull requests** lists the open pull requests you opened, in a **Ready for review** folder and a **Drafts** folder (folded).

In the report:

- Test files are links: each opens beside the report at the line where it first refers to the change. The JSON report lists those lines as `test_lines`.
- **Open on GitHub** at the top of a pull request's report.
- The description, comments, reviews and line conversations are shown as GitHub renders their Markdown: headings, tables, code, task lists, images and links. The HTML is filtered to a safe set of tags before it is shown. **Full window** opens the description and comments across the whole window to read them.
- **Switch to `branch`** at the top of a report, and a branch icon on each pull request in the sidebar, check out the pull request's branch by name: your changes are stashed, a local branch tracking `origin` is created if you have none, yours is fast-forwarded if it is only behind and left alone if it has its own commits. **Return** switches back and restores them. A pull request from a fork is checked out without a branch, as before.
- Diagrams in the full-window view can be dragged and zoomed (pinch or Ctrl/⌘-scroll), with −, + and Fit.

Faster to open:

- The report appears with links matched by name as soon as prflow has read the change, and switches to the editor's exact links a moment later at the same place, keeping your ticks. While you are writing a comment or have a diagram open full-window, it waits for you to click **Show them**.
- Pull request details from GitHub are fetched alongside the analysis instead of before it.
- Opening a pull request that is already loading reuses that load.
- The PR Flow output log shows how long each of prflow's stages took.
- `--emit-queries` with `-o` also writes the report matched by name.

## 0.12.3

- Two changed symbols that share a file and a name, such as a type and a value, keep separate ticks. Before, ticking one unticked the other, and the file's Viewed mark on GitHub flipped with it.

## 0.12.2

- Viewed on GitHub is updated even when your copy of the branch differs from the pull request: it has no line numbers and only you see it.
- The PR Flow output log records whether Viewed is synced, and each update.

## 0.12.1

- Each flow folds away under its heading.
- **Full window** opens a diagram across the whole window.
- The README starts with how to install.

## 0.12.0

- A call through an interface links to its implementations (up to six), from SCIP or the editor's language server.
- HTTP requests link to their route handlers in any framework: routes declared in code (Express-style routers, NestJS, FastAPI, Flask, Go and Rust routers), implied by file paths (Next.js, SvelteKit, Nuxt), or listed in a checked-in OpenAPI or Swagger spec.
- Requests in the change that do not link are listed with the reason.
- A `fetch` whose method is decided at runtime is no longer read as a request with a made-up method.
- The README lists the supported languages.
