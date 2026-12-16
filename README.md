# prflow

Shows how the changes in a pull request connect.

`prflow` maps every diff hunk to the symbol it touches (function, method, class, type, constant), links those symbols by the references between them, and prints each connected group as a **flow**: a reading order, a dependency graph and a static call sequence diagram. Changes that connect to nothing are listed flat, like a normal diff summary.

![A prflow report: the changed symbols of one flow in reading order, with the selected symbol's code beside them](docs/report.png)

The interactive report on a small made-up project. Each flow lists its changed symbols in reading order; selecting one shows its code, what it calls and what calls it.

![The dependency view of the same flow, centred on the selected symbol](docs/dependencies.png)

The same flow as a dependency graph, drawn around the selected symbol.

## Languages

| Language | Files | What is read |
|---|---|---|
| TypeScript, JavaScript | `.ts` `.tsx` `.mts` `.cts` `.js` `.jsx` `.mjs` `.cjs` | Functions, methods, classes, interfaces, types, enums, namespaces, module-level constants |
| Rust | `.rs` | Functions, methods, structs, enums, traits, modules, constants, macros |
| Python | `.py` | Functions, methods, classes, module-level assignments |
| Go | `.go` | Functions, methods, types, interfaces, top-level constants and variables |
| CSS, SCSS, Sass, Less | `.css` `.scss` `.sass` `.less` | Class rules only, so CSS-module uses such as `styles.tile` link to the rule |

Files in any other language still appear in the report, under "Other files" with their line counts, but get no symbols or flows. TypeScript is the only language used on a real codebase so far; the others have passed the fixture tests and a few runs on open-source repositories.

## Status

This is a personal project. What has and has not been exercised:

- **Tested automatically:** the analysis itself, by the unit tests and the fixture cases under `tests/fixtures` (TypeScript, Rust, Python and Go), on every push.
- **Used for real:** the command line and the VS Code extension on a TypeScript monorepo on an Apple Silicon Mac, by one person. Other languages have only been run against the fixtures and a few open-source repositories.
- **Tested only against a stand-in for GitHub:** much of what the extension sends to GitHub, including submitting a review, replying to and resolving conversations, marking files Viewed, and the "changes since my review" view. Expect rough edges there.
- **Never run:** the Windows build (none is published), the pull request comment workflow in `ci/github-workflow.yml`, and `--scip` with a Rust index.

The licence is Apache 2.0. The extension bundles Mermaid; see `vscode/THIRD-PARTY-NOTICES.md`.

## Install

You need a C compiler (for the tree-sitter grammars), Rust 1.85 or newer, and `git` on the PATH.

### 1. C compiler

Check whether you already have one:

```sh
cc --version
```

If that prints a version, skip to step 2. Otherwise:

| System | Command |
|---|---|
| macOS | `xcode-select --install` |
| Debian / Ubuntu | `sudo apt install build-essential` |
| Fedora | `sudo dnf install gcc` |
| Windows | Install "Desktop development with C++" from the Visual Studio Build Tools; the Rust installer offers to do this |

### 2. Rust

macOS and Linux:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Accept the default option. On Windows, download and run `rustup-init.exe` from <https://rustup.rs>.

The installer adds Cargo to the PATH for new shells only. Either open a new terminal, or load it into the current one:

```sh
. "$HOME/.cargo/env"
cargo --version
```

If a new terminal still reports `command not found: cargo` (this can happen with zsh), add the line to your shell profile:

```sh
echo '. "$HOME/.cargo/env"' >> ~/.zshrc
```

If you use [mise](https://mise.jdx.dev), `mise use -g rust` works instead of rustup.

### 3. prflow

From the folder that contains `Cargo.toml`:

```sh
cargo install --path .
```

This compiles prflow and copies the binary to `~/.cargo/bin`, so `prflow` works from any folder. The first build takes a minute or two. Run the same command again after updating the source.

To build without installing, use `cargo build --release`; the binary is then at `target/release/prflow`.

## Use

```sh
# Current branch (uncommitted changes included) against the default base branch
prflow

# Explicit range, HTML report
prflow --base origin/main --head my-branch --format html -o flow.html

# Markdown for a PR description or comment (GitHub renders the Mermaid blocks)
prflow --base origin/main | gh pr comment --body-file -
```

| Option | Meaning |
|---|---|
| `-C, --repo <DIR>` | Repository to analyse (default: current directory) |
| `--base <REF>` | Branch or commit the PR targets. Guessed from `origin/HEAD`, `main` or `master` |
| `--head <REF>` | Commit to analyse. Default: the working tree |
| `--scip <FILE\|auto>` | SCIP index of the head revision for exact references, or `auto` to build and cache one. Repeatable |
| `--scip-root <DIR>` | Directory the index paths are relative to, if not the repository root |
| `--hops <N>` | Unchanged symbols allowed between two changed ones (default 1) |
| `--order top-down\|bottom-up` | Callers first (default) or dependencies first |
| `-f, --format markdown\|html\|json` | Output format (default markdown) |
| `--editor vscode\|cursor\|none` | Editor that line links in the HTML report open (default vscode) |
| `--ticket-url <TEMPLATE>` | Link for the issue key in the branch name, with `{key}` where the key goes |
| `--exact-base` | Compare with the base commit itself rather than where the branch split from it, for "what changed since this commit" |
| `--ticket-from <TEXT>` | Extra text to find the issue key in when the branch name has none, such as a PR title |
| `--timings` | Print how long each stage took, to stderr |
| `-o, --output <FILE>` | Write to a file instead of stdout |

### Interactive HTML report

`--format html` writes a single self-contained page (Mermaid is loaded from a CDN; without network access the diagrams fall back to their source text). Diagrams render as they scroll into view, so long reports open immediately.

- Click a symbol in the reading order, a node in the dependency graph, or an arrow label in a sequence diagram to open its code beside the diagrams.
- Changed lines are highlighted. Lines that refer to another symbol in the flow are marked and link to it.
- "Calls" and "Called by" list each connection with its line numbers; clicking a caller jumps to the calling line.
- Removed lines are shown in red above the line they sat before.
- "Outside this PR" lists unchanged code that calls or uses a changed symbol, which is where a change can break something the diff does not show.
- Tick boxes track what you have reviewed, with `j`/`k` to move, `n` for the next unreviewed symbol and `x` to tick. In a browser the ticks are kept in that browser's storage.
- The dependency graph can show the whole flow, the selected symbol and its neighbours, or one box per file.
- Line numbers open that line in your editor. Links point at the repository on disk, so they show the checked-out version, which can differ from `--head` if that commit is not checked out.

The diff is taken from the merge base of `--base` and the head, the same as a GitHub PR.

## Exact references with SCIP

Without an index, references are matched by name. A [SCIP](https://github.com/sourcegraph/scip) index records, from the language's own compiler, where every symbol is defined and used, so links are exact.

### Automatic

```sh
prflow --base origin/main --scip auto
```

prflow picks the indexer from the repository (`scip-typescript` for JavaScript/TypeScript, with workspace flags for pnpm and Yarn; `rust-analyzer scip` for Rust), runs it, and caches the result in `.git/prflow/<commit>.scip`. The next run on the same commit reuses it.

- When `--head` names a commit that is not checked out, the index is built in a temporary git worktree. `node_modules` folders are symlinked in from your checkout so imports between workspace packages resolve, and the worktree is removed afterwards. A PR that changes dependencies is indexed against the ones you have installed.
- A working tree with uncommitted changes is indexed every time, since it has no commit to cache under.
- The JavaScript indexer runs through `npx`, so Node must be installed. The first run downloads it.
- If indexing fails, prflow warns and falls back to name matching.

### From an editor

An editor that already has a language server running can answer the same questions without an index. This is what the VS Code extension does.

```sh
prflow --base origin/main --emit-queries > queries.json   # positions to resolve
# ...resolve them, writing links.json...
prflow --base origin/main --links links.json
```

`queries.json` lists `refs` (identifiers to find the definition of), `defs` (symbol names to find all references of) and `impls` (the member calls among `refs`, whose targets may have implementations), each as `file`, 0-based `line` and UTF-16 `col`. `links.json` answers with `definitions` (`file`, `line`, `col`, `to_file`, `to_line`, `to_col`), `references` (`file`, `line`, `col`, `uses: [{file, line, col}]`) and `implementations` (`file`, `line`, `col` of a definition, `impls: [{file, line, col}]` where it is implemented). Only identifiers that could link changed code are listed, so the number of lookups stays small. With `--links`, name matching is not used at all.

### Manual

```sh
npx @sourcegraph/scip-typescript index          # add --pnpm-workspaces in a pnpm monorepo
prflow --base origin/main --scip index.scip
```

Build the index on the same revision you analyse. Files the index does not cover fall back to name matching, and the report header says which method was used.

## How it works

1. `git diff -U0` gives the changed line ranges. Blank-line changes are ignored.
2. Tree-sitter parses each changed file. Each changed line is attributed to the innermost definition around it. Decorators, attributes and doc comments belong to the definition they sit on. Changes to imports and comments alone are not symbols.
3. Each identifier inside a changed symbol is resolved to a definition, via SCIP or by name.
4. Symbols joined by references form a graph. Two changed symbols also link when one reaches the other through a chain of calls across up to `--hops` unchanged symbols; those are shown greyed as context.
5. Each connected component is ordered by a depth-first walk from its entry points (symbols nothing else in the flow refers to), following calls in source order before type and constant uses.
6. The sequence diagram walks the same calls from each entry point. Calls inside `if` and loop bodies are wrapped in `alt` / `opt` / `loop` blocks labelled with the condition.

Changed test code is kept out of the graph and listed under the flow it exercises.

Two reverse lookups run after the graph is built:

- **Unchanged callers.** For each modified symbol, every unchanged definition that mentions its name is resolved, and the ones that really point at it are listed (up to 8, with a count of the rest).
- **Removed symbols.** Each changed file is also parsed at the base revision. A definition whose every line was removed, and which has no counterpart in the new file, is reported. If a new symbol with the same name appears elsewhere it is marked as moved. Otherwise the repository is searched by name for remaining mentions, which are reported as "possibly still referenced".

## What it flags

These are leads, worked out from structure alone. Each appears on the symbol in every output format.

- **Signature changed.** A function or method whose parameters or return type differ from the base revision. When unchanged code outside the PR calls it, the flag says how many callers were not updated. Layout-only changes are ignored.
- **No test refers to it.** A modified function, method or class that unchanged code outside the PR uses, and that no test refers to. If tests exist but none changed in this PR, that is noted more quietly. Without exact references, a test that reaches the code only through an untyped value can be missed, so this can over-warn.

## Tests to run

Each flow lists the test files that refer directly to one of its changed symbols, whether or not the PR changed them, and the isolated changes get one list between them. A test counts when it sits in a test file (`*.spec.*`, `*.test.*`, `*_test.*`, `test_*`, or under `test/`, `tests/`, `__tests__/` or `e2e/`) or is marked as a test in the source, such as `#[test]` in Rust. Only direct references count: a test that reaches the code through something else is not listed. In JSON the lists are `flows[].run_tests` and `isolated_run_tests`.

## Links beyond calls

- **HTTP requests to route handlers.** A request with a literal path (`client.get('/api/users/' + id)` is not one; a string or template literal is) links to the route handler whose method and path match, in any framework and any language of the repository, so a TypeScript frontend reaches a Go, Python or Rust backend. `fetch(url)` with a URL built at runtime is noted as a request but never linked. The request path may carry a prefix such as `/api`; parameters (`:id`, `{id}`, `<int:id>`, `[id]`, `*`) and interpolated values match anything. A request that fits more than one route equally well is left unlinked. Requests in changed code that do not link are listed under "Requests not linked" with the reason (URL built at runtime, no matching route, or N routes match equally), so a missing link reads as unknown rather than as no connection. Routes are found in three ways.
  - *Declared in code*, as an HTTP verb, a path and a handler: `app.get('/users', handler)` and `router.post('/users/:id', mw, handler)` (Express, Fastify, Hono, Koa router, also `app.route('/x').get(handler)`); decorators named as a verb in any case or in the `GetMapping` style, with a class prefix from `@Controller`, `@RequestMapping` or `@Route` (NestJS); Python `@app.get("/x")`, `@router.post("/x")` and `@app.route("/x", methods=[...])`, with the prefix of an `APIRouter(prefix=...)` or `Blueprint(url_prefix=...)` in the same file (FastAPI, Flask); Go `r.GET("/x", h)`, `r.Get("/x", h)`, `mux.HandleFunc("GET /users/{id}", h)`, `http.HandleFunc("/x", h)` and gorilla `.Methods("GET")`, with `Group` prefixes in the same function and chi `Route`; Rust axum `.route("/x", get(h).post(h2))` and actix or rocket `#[get("/x")]`. `router.get('/x', h)` and `client.get('/x', cfg)` look alike, so a call counts as a route only when a later argument is a function written in place, or a name of a function defined in the file or named in its imports (object literals, config-like names and `await`ed or `.then`ed calls are requests). When unsure it is a request. A handler passed by name links to the one function or method of that name, in the same file, else in a file the route's file imports, else anywhere in the repository; otherwise the link goes to the code that registers the route.
  - *Implied by the file's path*: Next.js `app/**/route.ts` (one route per exported `GET`, `POST`, ...) and `pages/api/**`, SvelteKit `src/routes/**/+server.ts`, and Nuxt or Nitro `server/api/**` and `server/routes/**`. Route groups such as `(shop)` are dropped, `[id]` is a parameter and `[...slug]` matches the rest.
  Routes in other languages are read only when the changed code makes a request, and only in files that contain a quoted path.
  - *Listed in an OpenAPI or Swagger spec* checked into the repository: `openapi`, `swagger` or `*.openapi` with a `.json`, `.yaml` or `.yml` extension and a top-level `openapi` or `swagger` key, read from the analysed revision. Each `get`, `post`, `put`, `patch` and `delete` operation has its full path, so the guessed prefix is not needed: the base path is Swagger 2 `basePath`, or the path of the OpenAPI 3 `servers` URLs when they all share it (none if they differ or hold `{variables}`). The handler is found by `operationId` among the functions and methods of the repository outside test code: a name equal to the id; else `Container_name`, `Container.name` or `Container#name` for a method of that class (NestJS); else the longest function name followed by `_` at the start of the id (FastAPI). Only a unique match counts, so an operation whose handler is missing or ambiguous adds nothing. A spec route replaces the code route of the same handler and method, and a route that matches the whole request path beats any route matching only its end.
- **Events, queue jobs and messages.** `emit('user.created')` links to every handler decorated `@OnEvent('user.created')`; `queue.add('send-email')` to `@Process('send-email')`; `send`/`emit` of a pattern to `@MessagePattern`/`@EventPattern`. The name must be a plain string and match exactly.
- **Migrations to entities.** In a file whose path contains "migration", a table named in an SQL string links that method to the entity mapped to the table by `@Entity('name')`, `@Entity({ name })`, or the class name in snake case. A table that two entities claim is left unlinked.
- **CSS modules.** `styles.tile` links to the `.tile` rules of the stylesheet imported as `styles`, when the import is a relative path. Each class rule is a symbol, so a changed rule shows which components use it.

## Order and one commit at a time

Flows and isolated changes are listed with the most to check first: warnings weigh most, then notes and the number of outside callers.

To look at one commit of a branch, compare it with its parent:

```sh
prflow --base <commit>^ --head <commit>
```

## Tests

```sh
cargo test
```

Besides unit tests, `tests/fixtures` holds small before-and-after projects in TypeScript, Rust, Python and Go. Each is committed to a scratch repository, analysed, and a plain-text digest of the report is compared with its `expected.txt`. After an intended change in behaviour, regenerate the digests with `PRFLOW_BLESS=1 cargo test --test fixtures` and review the diff.

## Posting the report on pull requests

`ci/github-workflow.yml` is an example GitHub Actions workflow that builds prflow, runs it on each pull request and keeps one comment up to date with the Markdown report. Copy it to `.github/workflows/prflow.yml` and set the repository URL at the top. It has not been run against a real repository.

## Limits

- The sequence diagram is static: it shows calls that can happen, in source order, not a recorded run.
- Name matching drops a link when a name is ambiguous, so it errs towards missing links rather than wrong ones. Method calls are matched only when the calling file mentions the owning type.
- Calls through events, queues, callbacks passed as values, reflection or string lookups are not references and do not link. Across a process boundary only requests with a literal path to NestJS-style routes are linked (see above); other frontend to backend calls are not.
- With SCIP or editor links, a call through an interface links to the interface and up to six implementations; name matching links neither.
- Mentions of a removed symbol are found by name, not resolved, and import statements are not searched. A removed symbol that shares its name with a surviving one is not checked.
- Unchanged callers are capped at 400 candidate definitions per symbol, so a very widely used name can be under-counted.
- Untracked files are not part of `git diff`; `git add -N` them first.
- Only the languages listed under [Languages](#languages) are analysed. Adding one means a grammar crate plus a case in `classify` in `src/lang.rs`.

## Layout

| File | Role |
|---|---|
| `src/git.rs` | Diff parsing, reading files from the work tree or a revision |
| `src/lang.rs` | Tree-sitter: definitions, references, control-flow context |
| `src/resolve.rs` | SCIP and name-based reference resolution |
| `src/graph.rs` | Graph building, components, ordering, sequence diagrams |
| `src/report.rs` | Report model; Markdown and JSON output |
| `src/report.html` | Interactive viewer, embedded in the binary |
| `src/autoindex.rs` | `--scip auto`: running the indexer and caching |
| `src/main.rs` | CLI and hunk-to-symbol attribution |
