# Contributing

Thanks for taking an interest. prflow is a personal project, so replies may take a few days.

## Before you start

- **Bugs:** open an issue with the bug template. A small made-up example that shows the problem
  helps the most. Please don't paste code you aren't allowed to share.
- **Larger changes:** open an issue first to talk it through, so nobody spends time on something
  that won't fit.
- **Security problems:** see [SECURITY.md](SECURITY.md). Don't open a public issue.

## Building and testing

You need Rust (stable) and git. Node.js is only needed to package the extension.

```sh
cargo build --release      # the CLI, at target/release/prflow
cargo test                 # unit tests and the fixture cases
node --check vscode/extension.js
vscode/package.sh          # a .vsix for your machine
```

The fixture cases in `tests/fixtures/<case>/` hold a `before` and an `after` tree and the
`expected.txt` summary of the report. When you change behaviour on purpose, regenerate the
summaries with `PRFLOW_BLESS=1 cargo test --test fixtures` and check the diff before committing it.

`src/report.html` is built into the binary, so rebuild after editing it.

## Pull requests

- Keep each pull request to one change, and say in the description what it changes for someone
  using prflow.
- Add or update a fixture case when you change what the report contains.
- Add a line to the top section of [CHANGELOG.md](CHANGELOG.md) in plain words. The release notes
  come from there.
- The extension is plain JavaScript with no build step, and the CLI keeps its dependencies few.
  Please keep it that way unless there's a strong reason.

By contributing you agree that your work is licensed under the project's
[Apache 2.0 license](LICENSE), and to follow the [code of conduct](CODE_OF_CONDUCT.md).
