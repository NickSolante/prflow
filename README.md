# prflow

Shows how the changes in a pull request connect.

A diff lists changes file by file. prflow works out which function, method, class or type each changed line belongs to, links those symbols by the calls and references between them, and groups connected changes into **flows**. Each flow gets a reading order, a dependency graph and a call sequence diagram, so you can review a change in the order it runs rather than the order the files sort in. Changes that connect to nothing are listed on their own.

![A prflow report: the changed symbols of one flow in reading order, with the selected symbol's code beside them](docs/report.png)

*One flow of the interactive report. Selecting a symbol shows its code, what it calls and what calls it.*

![The dependency view of the same flow, centred on the selected symbol](docs/dependencies.png)

*The same flow as a dependency graph around the selected symbol.*

## Get it

### VS Code extension

The easiest way to use prflow. It lists your pull requests, runs the analysis, shows the report beside your code, and lets you comment, review and mark files Viewed on GitHub from it.

1. Download the `.vsix` for your machine from the [releases page](https://github.com/NickSolante/prflow/releases): `darwin-arm64` (Apple Silicon Mac), `darwin-x64` (Intel Mac) or `linux-x64`.
2. Install it:

   ```sh
   code --install-extension prflow-darwin-arm64-0.13.1.vsix
   ```

3. On macOS, the bundled binary is not notarised, so allow it once:

   ```sh
   xattr -dr com.apple.quarantine ~/.vscode/extensions/*prflow*/bin
   ```

The binary is bundled, so you don't need Rust. See [vscode/README.md](vscode/README.md) for what the extension does.

### Command line

You need Rust 1.85 or newer, a C compiler and `git`.

```sh
cargo install --git https://github.com/NickSolante/prflow
```

This puts `prflow` in `~/.cargo/bin`. From a clone, use `cargo install --path .` instead.

<details>
<summary>No Rust or C compiler yet?</summary>

| System | C compiler |
|---|---|
| macOS | `xcode-select --install` |
| Debian / Ubuntu | `sudo apt install build-essential` |
| Fedora | `sudo dnf install gcc` |
| Windows | "Desktop development with C++" from the Visual Studio Build Tools (the Rust installer offers it) |

Rust, on macOS and Linux:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

On Windows, run `rustup-init.exe` from <https://rustup.rs>. With [mise](https://mise.jdx.dev), `mise use -g rust` also works. If a new zsh still says `command not found: cargo`, add `. "$HOME/.cargo/env"` to `~/.zshrc`.

</details>

## Use

```sh
# Current branch, uncommitted changes included, against the default branch
prflow

# A range, as an interactive HTML page
prflow --base origin/main --head my-branch --format html -o flow.html

# Markdown for a PR comment (GitHub renders the diagrams)
prflow --base origin/main | gh pr comment --body-file -

# One commit on its own
prflow --base <commit>^ --head <commit>
```

Like a GitHub PR, the diff is taken from where the branch split from `--base`.

| Option | Meaning |
|---|---|
| `-C, --repo <DIR>` | Repository to analyse (default: current directory) |
| `--base <REF>` | Branch or commit the PR targets. Guessed from `origin/HEAD`, `main` or `master` |
| `--head <REF>` | Commit to analyse. Default: the working tree |
| `-f, --format markdown\|html\|json` | Output format (default markdown) |
| `-o, --output <FILE>` | Write to a file instead of stdout |
| `--scip <FILE\|auto>` | Use a SCIP index for exact links, or `auto` to build and cache one. Repeatable |
| `--scip-root <DIR>` | Directory the index paths are relative to, if not the repository root |
| `--hops <N>` | Unchanged symbols allowed between two linked changes (default 1) |
| `--order top-down\|bottom-up` | Callers first (default) or dependencies first |
| `--editor vscode\|cursor\|none` | Editor that line links in the HTML report open (default vscode) |
| `--ticket-url <TEMPLATE>` | Link for the issue key in the branch name, with `{key}` where the key goes |
| `--ticket-from <TEXT>` | Extra text to find the issue key in, such as a PR title |
| `--exact-base` | Compare with the base commit itself, not where the branch split from it |
| `--timings` | Print how long each stage took, to stderr |

## What the report shows

Flows are sorted so the ones with the most to check come first.

For each flow:

- **Reading order.** Starts from the entry points, the symbols nothing else in the flow uses, and follows calls in source order.
- **Dependency graph.** Shows the whole flow, the selected symbol and its neighbours, or one box per file. Unchanged symbols that join two changes appear greyed.
- **Sequence diagram.** Shows the calls that can happen, in source order. Calls inside `if` and loop bodies are wrapped in `alt`, `opt` and `loop` blocks labelled with the condition.
- **Outside this PR.** Lists unchanged code that calls a changed symbol. This is where a change can break something the diff doesn't show.
- **Tests to run.** Lists the test files that refer directly to a changed symbol, whether or not the PR touched them. Each opens at the line where it first refers to the change (in JSON, `test_lines`).

Each symbol can carry flags. These are leads worked out from the structure of the code alone:

- **Signature changed.** The parameters or return type differ from the base. If code outside the PR calls the symbol, the flag says how many of those callers were not updated.
- **No test refers to it.** Code outside the PR uses the symbol, but no test does.
- **Removed.** The symbol was deleted. If something with the same name was added elsewhere, it is marked as moved. If its name still appears in the repository, it is marked "possibly still referenced".

The HTML report is a single page. Click any symbol to see its code with the changed lines highlighted. Removed lines appear in red, and links lead to the other symbols in the flow. Tick boxes track what you have reviewed. Use `j` and `k` to move, `n` to go to the next unreviewed symbol and `x` to tick. Following a name out of the code panel adds a Back button (or press `b`), and a symbol's code reopens where you left it. In a large symbol, unchanged stretches fold away (open them whole or 20 lines at a time), and `]` and `[` step between its changes. Line numbers open the file in your editor. Each flow folds away under its heading, and **Full window** opens a diagram across the whole window, where you can drag to move around and pinch or Ctrl/⌘-scroll to zoom.

## How links are found

prflow can find links in three ways, from most exact to least:

1. **From your editor.** The VS Code extension asks the language server where each identifier is defined, what refers to each changed symbol, and what implements an interface method.
2. **From a SCIP index.** A [SCIP](https://github.com/sourcegraph/scip) index records every definition and use, as the compiler sees them. `--scip auto` builds one with `scip-typescript` or `rust-analyzer` and caches it in `.git/prflow/`. If that fails, prflow falls back to name matching.
3. **By name.** This is the fallback. When a name is ambiguous, prflow leaves it unlinked instead of guessing.

The report header says which way was used. With the first two, a call through an interface also links to up to six implementations, labelled "through Interface.method".

<details>
<summary>Supplying editor links yourself</summary>

```sh
prflow --base origin/main --emit-queries > queries.json
# resolve the positions, writing links.json
prflow --base origin/main --links links.json
```

`queries.json` has three lists, each entry a `file`, a 0-based `line` and a UTF-16 `col`:

- `refs`: identifiers to find the definition of.
- `defs`: symbols to find all references to.
- `impls`: member calls whose targets may have implementations.

`links.json` answers them:

- `definitions`: `file`, `line`, `col`, `to_file`, `to_line`, `to_col`.
- `references`: `file`, `line`, `col`, and `uses: [{file, line, col}]`.
- `implementations`: `file`, `line`, `col`, and `impls: [{file, line, col}]`.

With `--links`, name matching is not used at all. Adding `--format html -o report.html` to the `--emit-queries` run also writes the report matched by name, to show while the editor works on the answers.

</details>

### Links beyond calls

Some code is connected by strings, not by calls. prflow links these cases:

- **HTTP requests to route handlers.** A request whose path is a string or template literal, such as `` fetch(`/api/users/${id}`) `` or `api.post('/users', body)`, links to the handler for that method and path. This works across languages, so a TypeScript frontend can reach a Go, Python or Rust backend. If more than one route fits equally well, nothing is linked. Requests that don't link are listed in the report with the reason: URL built at runtime, no matching route, or several routes match.
- **Events, queue jobs and messages.** `emit('user.created')` links to `@OnEvent('user.created')`, `queue.add('send-email')` to `@Process('send-email')`, and `send` or `emit` to `@MessagePattern` and `@EventPattern`.
- **Migrations to entities.** A table named in a migration's SQL links to the entity mapped to that table.
- **CSS modules.** `styles.tile` links to the `.tile` rule in the stylesheet imported as `styles`.

Routes come from three places:

| Source | Examples |
|---|---|
| Declared in code | Express, Fastify, Hono and Koa (`router.get('/x', handler)`); NestJS (`@Get` with a `@Controller` prefix); FastAPI and Flask (`@app.get`, `@app.route(..., methods=[...])`, with router prefixes in the same file); Go (`net/http`, gin, echo, chi, gorilla); Rust (axum, actix, rocket) |
| The file's path | Next.js `app/**/route.ts` and `pages/api/**`, SvelteKit `+server.ts`, Nuxt and Nitro `server/api/**` |
| An OpenAPI or Swagger spec in the repository | Each operation's `operationId` names its handler, which is matched to a function or method by name |

`router.get('/x', h)` and `client.get('/x', options)` look the same, so a call counts as a route only when it is passed a handler function. When prflow is unsure, it treats the call as a request.

## Languages

| Language | Files | What is read |
|---|---|---|
| TypeScript, JavaScript | `.ts` `.tsx` `.mts` `.cts` `.js` `.jsx` `.mjs` `.cjs` | Functions, methods, classes, interfaces, types, enums, namespaces, module-level constants |
| Rust | `.rs` | Functions, methods, structs, enums, traits, modules, constants, macros |
| Python | `.py` | Functions, methods, classes, module-level assignments |
| Go | `.go` | Functions, methods, types, interfaces, top-level constants and variables |
| CSS, SCSS, Sass, Less | `.css` `.scss` `.sass` `.less` | Class rules only |
| YAML | `.yaml` `.yml` (not `pnpm-lock.yaml`) | Keys in the top two levels, such as `jobs.test` or `services.api`. A file with several documents names each by its `kind` and `metadata.name`. YAML keys never link into flows. |
| Terraform | `.tf` `.tfvars` | Top-level blocks, named as Terraform refers to them (`aws_s3_bucket.logs`, `data.aws_ami.ubuntu`, `var.region`, `module.vpc`, `local.name`). References between blocks link them into flows, within the same folder only. |

Files in other languages are listed under "Other files" with their line counts.

## Status

prflow is a personal project, licensed under Apache 2.0. Here is how much each part has been tested:

- **In daily use:** the command line and the VS Code extension, on a TypeScript monorepo, on an Apple Silicon Mac.
- **Tested on every push:** the analysis, by unit tests and small before-and-after projects in TypeScript, Rust, Python and Go. Other languages have also been run on a few open-source repositories.
- **Tested only against a stand-in for GitHub:** most of what the extension posts to GitHub, such as reviews, replies, resolving conversations and Viewed marks.
- **Never run:** Windows (there is no build for it), the example PR-comment workflow in `ci/github-workflow.yml`, and `--scip` with a Rust index.

## Limits

- The sequence diagram is static. It shows the calls that can happen, not a recorded run.
- Callbacks passed as values, reflection, and lookups by string other than the cases above are not followed.
- With name matching, a method call links only when the calling file mentions the type that owns the method. A call through an interface links nowhere.
- A request links only when its path is written in the code. It doesn't link when the path is joined with `+`, passed in an options object, or prefixed by a router mounted in another file.
- Mentions of a removed symbol are found by name, not resolved.
- Each changed symbol has at most 400 possible unchanged callers checked, so a very common name can be under-counted.
- Untracked files are not in `git diff`. Run `git add -N` on them first.
- The macOS binaries are not signed or notarised, and nothing is on the VS Code Marketplace yet.

## Development

```sh
cargo test                                   # unit tests and fixtures
PRFLOW_BLESS=1 cargo test --test fixtures    # accept an intended change, then review the diff
node --check vscode/extension.js
```

Each case in `tests/fixtures` holds a `before` and an `after` project. The test commits both to a scratch repository, runs prflow on them, and compares a text summary of the report with `expected.txt`.

| File | Role |
|---|---|
| `src/main.rs` | CLI, and mapping each hunk to a symbol |
| `src/git.rs` | Diffs, and reading files from the working tree or a revision |
| `src/lang.rs` | Tree-sitter: definitions, references, routes and requests |
| `src/resolve.rs` | Resolving references by name, SCIP or editor links |
| `src/openapi.rs` | Reading OpenAPI and Swagger specs |
| `src/graph.rs` | Flows, ordering and sequence diagrams |
| `src/report.rs`, `src/report.html` | Markdown, JSON and the HTML viewer |
| `src/autoindex.rs` | `--scip auto` |
| `vscode/` | The extension, in plain JavaScript with no build step |

To add a language, add its tree-sitter grammar crate and a case in `classify` in `src/lang.rs`.

The extension bundles Mermaid (MIT); see `vscode/THIRD-PARTY-NOTICES.md`.
