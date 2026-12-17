# Changelog

Each release's notes on GitHub are its section here. Add a section for the new version before tagging it; the release fails without one.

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
