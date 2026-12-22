# prflow

[![Release](https://img.shields.io/github/v/release/NickSolante/prflow)](https://github.com/NickSolante/prflow/releases)
[![CI](https://github.com/NickSolante/prflow/actions/workflows/extension.yml/badge.svg)](https://github.com/NickSolante/prflow/actions/workflows/extension.yml)
[![License](https://img.shields.io/github/license/NickSolante/prflow)](LICENSE)

**Review a pull request in the order the code runs, not the order the files sort in.**

A diff lists changes file by file. prflow works out which function, method, class or type each changed line belongs to, links those symbols by the calls and references between them, and groups connected changes into **flows**. Each flow gets a reading order, a dependency graph and a call sequence diagram. Changes that connect to nothing are listed on their own.

It runs on your machine, uses no AI, and comes as a command-line tool and a VS Code extension that reviews on GitHub or GitLab for you.

**[Try the live demo →](https://nicksolante.github.io/prflow/demo/)** prflow's report for a real Vite pull request, in your browser. Nothing to install.

[![prflow on a Vite pull request: following a link to a helper, ticking a symbol, and the dependency graph where six changed functions in six files lead to one new helper](docs/demo.gif)](https://nicksolante.github.io/prflow/demo/)

*[vitejs/vite#24107](https://github.com/vitejs/vite/pull/24107) touches seven files, but it is one idea: a new helper and the six places that now call it.*

**Contents:** [Why](#why-prflow) · [A tour](#a-tour) · [What's supported](#whats-supported) · [Get it](#get-it) · [Use](#use) · [What the report shows](#what-the-report-shows) · [How links are found](#how-links-are-found) · [Why it works this way](#why-it-works-this-way) · [Status](#status) · [Limits](#limits) · [Development](#development)

## Why prflow

Reviewing a pull request means rebuilding, in your head, what the author already knew: which change is the entry point, what it calls, and which of the twenty files are one idea and which are three. GitHub sorts files alphabetically, so a controller, the service it calls and the helper that service needs can sit pages apart, and the reviewer pieces them back together by scrolling.

prflow does that piecing together before you start:

- **It finds the story.** Changes that call or use each other become one flow, read from the entry point down. A PR that is really three changes shows up as three flows.
- **It shows the edges.** Unchanged code that calls something the PR changed is listed, because that is where a change breaks something the diff doesn't show.
- **It keeps you honest.** Tick each symbol as you review it. New commits untick what they touched, so "what changed since I last looked" is always one click away.
- **It doesn't guess.** Links come from the code's structure, never from a model. The same PR gives the same report every time, and when prflow can't tell, it leaves a link out and says so.

## A tour

### Every flow, three ways

![A prflow report: the changed symbols of one flow in reading order, with the selected symbol's code beside them](docs/report.png)

The **reading order** lists a flow's symbols callers-first. The **dependency graph** shows the same flow as boxes and arrows, and greys out unchanged code that joins two changes:

![The dependency view of a flow, centred on the selected symbol](docs/dependencies.png)

The **call sequence** shows what can happen when the entry point runs, in source order. Calls inside `if` and loop bodies are wrapped in `alt`, `opt` and `loop` blocks labelled with the condition, so the branches are visible at a glance:

![A call sequence diagram: a loop over users with an alt block for the invite code](docs/sequence.png)

### Review without leaving your editor

The VS Code extension lists your pull requests, runs prflow on the one you pick and opens the report beside your code. From the report you can comment on a line, suggest a change, reply to and resolve conversations, approve or request changes. Ticking every symbol in a file marks it **Viewed** on GitHub, and the other way round.

Comments work in VS Code's own diff editor too: **Open diff**, press **+** on a changed line, and it joins the same review.

It also brings in what the code host knows. Failing checks and the lines they point at appear in the header and under the code, the issue the pull request closes is linked, and each file says how often it changed in the past year and by whom:

![The report in VS Code: a failing check shown under the line it points at, the linked issue, and a review with one comment waiting](docs/review.png)

*A made-up pull request: the failing test appears under the line it points at, and a comment waits in the review until it is submitted.*

### What went away

A call the pull request deleted is as easy to miss. When `save()` no longer calls `checkPermission()` and both still exist, prflow says so on `save` and draws the lost call in red.

Deleted functions are easy to miss in a diff. prflow lists every removed symbol with its old code, says whether it moved, and searches the repository for anything that still mentions it:

![The Removed symbols table: one row open to show the removed line, and one marked possibly still referenced](docs/removed.png)

### What only looks like a change

A symbol whose lines were only reformatted is marked **formatting only**, and can be hidden. A block that moved says where it came from, and where a line was edited, the words that changed are highlighted. When prflow can't be sure that whitespace doesn't matter (Python indentation, YAML, strings), it treats it as a real change.

### Infrastructure as well as code

YAML and Terraform are read too. A Terraform change names its blocks the way Terraform does, and references between blocks link them into flows, so a new variable sits with the resources that use it:

![A Terraform flow: an output uses a bucket, which uses two locals that use a new variable](docs/terraform.png)

## What's supported

### Languages

| Language | Files | What is read |
|---|---|---|
| TypeScript, JavaScript | `.ts` `.tsx` `.mts` `.cts` `.js` `.jsx` `.mjs` `.cjs` | Functions, methods, classes, interfaces, types, enums, namespaces, module-level constants |
| Rust | `.rs` | Functions, methods, structs, enums, traits, modules, constants, macros |
| Python | `.py` | Functions, methods, classes, module-level assignments |
| Go | `.go` | Functions, methods, types, interfaces, top-level constants and variables |
| Java | `.java` | Classes, interfaces, enums, records, methods, constructors, constants |
| C# | `.cs` | Classes, interfaces, structs, enums, records, methods, constructors, properties, constants |
| CSS, SCSS, Sass, Less | `.css` `.scss` `.sass` `.less` | Class rules only, linked to the CSS modules that use them |
| Terraform | `.tf` `.tfvars` | Top-level blocks, named as Terraform refers to them (`aws_s3_bucket.logs`, `data.aws_ami.ubuntu`, `var.region`, `module.vpc`, `local.name`). References between blocks link them into flows, within the same folder |
| YAML | `.yaml` `.yml` (not `pnpm-lock.yaml`) | Keys in the top two levels, such as `jobs.test` or `services.api`. A file with several documents names each by its `kind` and `metadata.name`, as Kubernetes manifests do. YAML keys are listed but never link into flows |
| OpenAPI, Swagger | `openapi.*`, `swagger.*`, `*.openapi.*` (JSON or YAML) | Operations, used to link requests to their handlers |

Files in other languages are listed under **Other files** with their line counts and an **Open diff** link.

### Links beyond calls

Some code is connected by strings, not by calls. prflow links these cases:

- **HTTP requests to route handlers.** A request whose path is a string or template literal, such as `` fetch(`/api/users/${id}`) `` or `api.post('/users', body)`, links to the handler for that method and path. This works across languages, so a TypeScript frontend can reach a Go, Python or Rust backend. Requests that don't link are listed with the reason: URL built at runtime, no matching route, or several routes match.
- **Events, queue jobs and messages.** `emit('user.created')` links to `@OnEvent('user.created')`, `queue.add('send-email')` to `@Process('send-email')`, and `send` or `emit` to `@MessagePattern` and `@EventPattern`.
- **Migrations to entities.** A table named in a migration's SQL links to the entity mapped to that table.
- **CSS modules.** `styles.tile` links to the `.tile` rule in the stylesheet imported as `styles`.
- **Terraform references.** `var.region`, `local.name`, `module.vpc` and `aws_s3_bucket.logs.arn` link to the block they name.

Routes come from three places:

| Source | Examples |
|---|---|
| Declared in code | Express, Fastify, Hono and Koa (`router.get('/x', handler)`); NestJS (`@Get` with a `@Controller` prefix); FastAPI and Flask (`@app.get`, `@app.route(..., methods=[...])`, with router prefixes in the same file); Go (`net/http`, gin, echo, chi, gorilla); Rust (axum, actix, rocket); Spring (`@GetMapping` and the rest, with a class prefix); ASP.NET Core (`[HttpGet]` with `[Route]`, and `app.MapGet`) |
| The file's path | Next.js `app/**/route.ts` and `pages/api/**`, SvelteKit `+server.ts`, Nuxt and Nitro `server/api/**` |
| An OpenAPI or Swagger spec in the repository | Each operation's `operationId` names its handler, which is matched to a function or method by name |

`router.get('/x', h)` and `client.get('/x', options)` look the same, so a call counts as a route only when it is passed a handler function. When prflow is unsure, it treats the call as a request.

### Where it runs

| | Supported |
|---|---|
| VS Code extension | Builds for Apple Silicon and Intel Macs, Linux (x64 and ARM64) and Windows (x64) |
| Code hosts | GitHub.com, GitHub Enterprise (GHE.com and Server), GitLab.com and self-managed GitLab. [What differs between them](vscode/README.md#code-hosts) |
| Command line | Anywhere Rust builds. Tested on macOS and Linux |
| Output | Interactive HTML, Markdown (GitHub renders its diagrams) and JSON |
| Editor links in the HTML report | VS Code or Cursor |
| Exact links | The editor's language server (in the extension), or a SCIP index from `scip-typescript` or `rust-analyzer` |

## Get it

### VS Code extension

The easiest way to use prflow. It lists your pull requests, runs the analysis, shows the report beside your code, and lets you comment, review and mark files Viewed on GitHub from it.

1. Download the `.vsix` for your machine from the [releases page](https://github.com/NickSolante/prflow/releases): `darwin-arm64` (Apple Silicon Mac), `darwin-x64` (Intel Mac), `linux-x64`, `linux-arm64` or `win32-x64` (Windows).
2. Install it:

   ```sh
   code --install-extension prflow-darwin-arm64-0.15.0.vsix
   ```

3. On macOS, the bundled binary is not notarised, so allow it once:

   ```sh
   xattr -dr com.apple.quarantine ~/.vscode/extensions/*prflow*/bin
   ```

The binary is bundled, so you don't need Rust. See [vscode/README.md](vscode/README.md) for everything the extension does.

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
- **Sequence diagram.** Shows the calls that can happen, in source order, with `alt`, `opt` and `loop` blocks for branches and loops.
- **Outside this PR.** Lists unchanged code that calls a changed symbol.
- **Tests to run.** Lists the test files that refer directly to a changed symbol, whether or not the PR touched them. Each opens at the line where it first refers to the change (in JSON, `test_lines`).

Each symbol can carry flags. These are leads worked out from the structure of the code alone:

- **Signature changed.** The parameters or return type differ from the base. If code outside the PR calls the symbol, the flag says how many of those callers were not updated.
- **No test refers to it.** Code outside the PR uses the symbol, but no test does.
- **Removed.** The symbol was deleted. If something with the same name was added elsewhere, it is marked as moved. If its name still appears in the repository, it is marked "possibly still referenced". Its old code folds open under it.

Also on the page:

- **Other files.** Files prflow doesn't read (JSON, Markdown, images, lockfiles), with their line counts, an **Open diff** link in VS Code, and the removed lines of a file that only lost code.
- **Unlinked requests.** Requests that matched no route, with the reason.
- **In the extension:** failing checks and the lines they point at, linked issues, file history, the pull request's description and conversations, and your review.

The HTML report is a single page. Click any symbol to see its code with the changed lines highlighted and removed lines in red; names at the end of a line jump to that symbol. Tick boxes track what you have reviewed. Use `j` and `k` to move, `n` to go to the next unreviewed symbol, `x` to tick and `b` to go back. In a large symbol, unchanged stretches fold away (open them whole or 20 lines at a time), and `]` and `[` step between its changes. Line numbers open the file in your editor. Each flow folds away under its heading, and **Full window** opens a diagram across the whole window, where you can drag to move around and pinch or Ctrl/⌘-scroll to zoom.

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

## Why it works this way

Most of prflow's choices come from one question: what does a reviewer need to trust the page in front of them?

- **No AI.** A model can summarise a diff, but it can't tell you which of its arrows are real. prflow's links come from definitions and references, so every arrow can be followed to a line of code, and the same PR always gives the same report.
- **A missing link beats a wrong one.** When a name matches two definitions, prflow links neither. A reviewer can spot a gap; a confident wrong arrow sends them reading the wrong code. The header always says how links were found, so you know how much to trust them.
- **Callers first.** The reading order starts where the change is entered (a route, a command, a public method) and works down, so you see *why* a helper changed before *how*. `--order bottom-up` flips it for people who prefer to build up from the leaves.
- **One unchanged step.** Two changes joined through one unchanged function are still one idea, so `--hops 1` links them and shows the joining function greyed. Allowing more would pull half the codebase into every flow.
- **Flags are leads, not verdicts.** "Possibly still referenced" and "no test refers to it" come from structure alone, so they are worded as things to check, not errors.
- **Your working copy is yours.** The extension never checks out a branch without asking, and switching to a pull request stashes your changes and can be undone in one click.
- **Nothing is posted against the wrong code.** If your copy of the branch differs from the pull request, line numbers could point at different lines there, so the extension refuses to post and says why.
- **Merging stays on the host.** Approving is part of reviewing; merging is a decision with branch protection, required checks and deploys behind it. After you approve, the extension sends you there to merge.
- **Viewed follows files, ticks follow symbols.** GitHub's Viewed mark is per file, so a file is marked only when every changed symbol in it is ticked, and a symbol whose code changes again is unticked.
- **Terraform links stay in their folder.** That is how Terraform scopes names: `var.region` in one module has nothing to do with `var.region` in another. YAML keys never link, because a config key doesn't name code the way a function call does.
- **It stays on your machine.** The command line makes no network requests (except `--scip auto`, which runs the indexer through `npx`). The extension talks only to the API of the host your repository is on. There is no telemetry. See [SECURITY.md](SECURITY.md).
- **The extension is plain JavaScript with no build step**, so what it sends to your code host can be read in one file, `vscode/hosts.js`.

## Status

prflow is a personal project, licensed under Apache 2.0. Here is how much each part has been tested:

- **In daily use:** the command line and the VS Code extension, on a TypeScript monorepo, on an Apple Silicon Mac.
- **Tested on every push:** the analysis, by unit tests and small before-and-after projects in TypeScript, Rust, Python, Go, Java, C#, Terraform and YAML. Other languages have also been run on a few open-source repositories.
- **Tested only against a stand-in:** most of what the extension posts, such as reviews, replies, resolving conversations and Viewed marks. That is all of what it posts to GitLab, and everything it does on GitHub Enterprise. Reading merge requests has been tried on GitLab.com.
- **Never used by a person:** the Windows and ARM Linux builds, and comments in VS Code's diff editor.
- **Never run:** `--scip` with a Rust index.

## Limits

- The sequence diagram is static. It shows the calls that can happen, not a recorded run.
- Callbacks passed as values, reflection, and lookups by string other than the cases above are not followed.
- With name matching, a method call links only when the calling file mentions the type that owns the method. A call through an interface links nowhere.
- A request links only when its path is written in the code. It doesn't link when the path is joined with `+`, passed in an options object, or prefixed by a router mounted in another file.
- A Terraform `module` block doesn't link into the module's folder, and nested blocks such as `lifecycle {}` count as part of the block they are in.
- prflow doesn't check that code or config is valid. Use your compiler, linter or `terraform validate` for that; the extension shows their failures when they run as GitHub checks (on GitLab, only which jobs failed).
- Mentions of a removed symbol are found by name, not resolved. So are calls the pull request removed, and only when the caller no longer mentions the name at all.
- In Java and C#, overloads that can't be told apart, two types with the same name, and C# namespaces give no link.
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
| `src/git.rs` | Diffs, file history, and reading files from the working tree or a revision |
| `src/lang.rs` | Tree-sitter: definitions, references, routes and requests; YAML keys and Terraform blocks |
| `src/resolve.rs` | Resolving references by name, SCIP or editor links |
| `src/openapi.rs` | Reading OpenAPI and Swagger specs |
| `src/graph.rs` | Flows, ordering and sequence diagrams |
| `src/report.rs`, `src/report.html` | Markdown, JSON and the HTML viewer |
| `src/autoindex.rs` | `--scip auto` |
| `vscode/` | The extension, in plain JavaScript with no build step |

To add a language, add its tree-sitter grammar crate and a case in `classify` in `src/lang.rs`. [CONTRIBUTING.md](CONTRIBUTING.md) has the rest, and [SECURITY.md](SECURITY.md) says how to report a vulnerability.

The extension bundles Mermaid (MIT); see `vscode/THIRD-PARTY-NOTICES.md`. The screenshots show made-up projects. The live demo and the GIF show [Vite](https://github.com/vitejs/vite) (MIT); `docs/demo/build.py` rebuilds the demo.
