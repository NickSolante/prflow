# Changelog

Each release's notes on GitHub are its section here. Add a section for the new version before tagging it; the release fails without one.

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
