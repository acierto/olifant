# Contributing to Olifant

Thank you for wanting to help. Olifant is an open source Postgres client, built in the open, and it gets better through outside contributions: bug reports, documentation, design feedback and code are all welcome. You do not need to have written Rust before to be useful here.

This guide explains how to get a change from an idea to a merged pull request.

## Ways to contribute

- **Report a bug.** See [Reporting bugs](#reporting-bugs).
- **Fix an issue.** Issues labelled [`good first issue`](https://github.com/acierto/olifant/labels/good%20first%20issue) are small and well described. [`help wanted`](https://github.com/acierto/olifant/labels/help%20wanted) issues are larger, and a maintainer has agreed they should be done.
- **Improve the documentation.** Every file on GitHub has an edit (pencil) button. Fixing one unclear sentence is a real contribution.
- **Propose a feature or a design change.** Start a thread in [Discussions](https://github.com/acierto/olifant/discussions).
- **Test on your platform.** Olifant runs on macOS, Linux and Windows. Reports from Linux and Windows are especially useful.
- **Review pull requests.** Trying someone's branch and saying what you saw helps maintainers a lot.

## Before you start

1. **Search first.** Check [open issues](https://github.com/acierto/olifant/issues) and discussions in case someone is already on it.
2. **Small fixes can go straight to a pull request.** Bug fixes, typos and small improvements do not need permission.
3. **Talk first for anything larger.** Open an issue or a discussion before you write code if your change adds a feature, changes how the interface looks or behaves, adds a dependency, or touches several crates. A few minutes of discussion is much cheaper than a pull request that cannot be merged.
4. **Say you are taking it.** Leave a comment on the issue so two people do not do the same work. If you stop, say so; nobody will mind.

## Reporting bugs

A good bug report lets someone else see the problem on their own machine. Please include:

- the Olifant version or commit, and your operating system
- the PostgreSQL server version, and how you connect (direct, or Google Cloud SQL)
- the steps that lead to the problem
- what you expected, and what happened instead
- a screenshot or a short recording, if the problem is visible

**Never paste passwords, connection strings that contain credentials, or real customer data** into an issue. Replace them with made-up values.

## Reporting security problems

Please do not open a public issue for a vulnerability. Report it privately through GitHub's "Report a vulnerability" button on the repository's Security tab. We will confirm that we received it and keep you informed while we fix it.

## Development setup

You need:

- Rust, installed with [rustup](https://rustup.rs). GPUI needs a nightly compiler, so `rust-toolchain.toml` pins one and rustup installs it the first time you run `cargo`; the core crates (`olifant-connect`, `olifant-catalog`, `olifant-engine`) also build on stable
- Git
- Docker with Compose, for the integration tests (they run against real PostgreSQL servers)
- on Linux, the system packages GPUI depends on:
  `sudo apt-get install cmake clang libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libfontconfig-dev libvulkan-dev libssl-dev libasound2-dev`
- on Windows, the Visual Studio Build Tools with the "Desktop development with C++" workload

Get the code and run the app:

```sh
git clone https://github.com/acierto/olifant.git
cd olifant
cargo run -p olifant-app
```

Before you push, run the same checks CI runs:

```sh
cargo build --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets
```

Unit tests need no database. The integration tests run against PostgreSQL 14 and 18, with and without TLS, started in Docker:

```sh
./scripts/fixture-up.sh
cargo test -p olifant-connect -p olifant-catalog -p olifant-engine --all-features
./scripts/fixture-down.sh
```

## Where things live

The workspace is split into small crates, so you can work on one part without learning all of it.

| Crate | What it does |
| --- | --- |
| `olifant-app` | Windows, panels and every view, built with GPUI |
| `olifant-connect` | Connection profiles, TLS and the Cloud SQL dialer |
| `olifant-engine` | Running statements, streaming rows, transactions |
| `olifant-catalog` | Reading schemas and generating DDL |
| `olifant-edit` | Turning grid edits into reviewed SQL |
| `olifant-plan` | Parsing and explaining query plans |

Most first contributions land in `olifant-app` (interface) or in `olifant-edit` and `olifant-plan`, which are plain logic and easy to test.

## Making a change

1. Fork the repository and create a branch from `main`. Name it after what it does, for example `fix/null-cell-edit` or `feat/copy-as-insert`.
2. Keep the change **small and focused**. One pull request should do one thing. If you find an unrelated problem on the way, open a second pull request for it.
3. **Add tests** for new behaviour and for bugs you fix. A test that fails before your change and passes after it is the best explanation of a fix.
4. **Update the documentation** when you change how something behaves.

### Changes to the interface

Olifant has a written UI spec ([`docs/design/ui-implementation-spec.md`](docs/design/ui-implementation-spec.md)), with the prototype next to it in `docs/design/`. Interface changes should follow it, or say in the pull request why they differ.

- Use the design tokens in `crates/olifant-app/src/theme.rs` for colour, spacing and type. Do not hard-code colours.
- Check your change in **both light and dark** themes.
- Make sure it works from the keyboard, and that focus is visible.
- Attach screenshots of both themes, or a short recording for anything that moves.

## Commit messages

- Write the subject in the imperative, under about 70 characters: "Fix crash when a cell is set to NULL".
- Use the body to explain why the change is needed, not what the diff already shows.
- Reference the issue: `Fixes #123`.

We squash on merge, so there is no need to tidy your history. During review, push new commits instead of force-pushing, so reviewers can see what changed.

## Pull requests

Open a draft pull request early if you want feedback on a direction. When it is ready, check that:

- [ ] it does one thing, and the description says what and why
- [ ] new behaviour has tests
- [ ] anything visible has screenshots in light and dark
- [ ] the interface matches the UI spec, or the description explains the difference
- [ ] `cargo build`, `cargo test` and `cargo clippy` pass
- [ ] the documentation is updated, if behaviour changed

A maintainer will review it. Review comments are about the code, and they are how the project keeps its quality; please do not read them as criticism of you. If a week passes without a reply, a polite reminder on the pull request is welcome.

### What we usually do not merge

- large refactors or new dependencies that were not discussed first
- features that work on only one platform, without a plan for the others
- anything that sends queries, data or usage information off the user's machine, unless it was discussed and agreed in an issue
- changes the author cannot explain

## AI-assisted contributions

You may use AI tools to help you write code or documentation. You are responsible for the result: read it, test it, and be able to explain every line in review. Pull requests that the author does not understand will be closed.

## Code of Conduct

Everyone taking part in this project follows our [Code of Conduct](CODE_OF_CONDUCT.md), which is based on the [Contributor Covenant](https://www.contributor-covenant.org). In short: be kind, assume good intent, and review the code, not the person. Report unacceptable behaviour privately, through the "Report a vulnerability" button on the repository's Security tab (say that it is a conduct report).

## Licence

By contributing, you agree that your contributions are released under the same licence as the project. The licence is still to be chosen and will be added as `LICENSE` in the repository root. You keep the copyright to your work. There is no contributor licence agreement to sign.

## Getting help

Stuck on the build, or unsure where a change belongs? Ask in [Discussions](https://github.com/acierto/olifant/discussions). Questions are welcome, and a half-finished draft pull request is a fine way to ask one.
