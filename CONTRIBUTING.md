# Contributing to macclean

## Find the code

| File | Responsibility |
|---|---|
| `src/main.rs` | App state, keyboard input, screen navigation and background jobs. |
| `src/ui.rs` | Terminal layout, result rows, size labels, warnings and key hints. |
| `src/scan.rs` | Filesystem traversal, progress, logical and allocated sizes, duplicate verification. |
| `src/rules.rs` | Cleanup categories, project activity and reasons shown to the user. |
| `src/clean.rs` | Selection, overlapping paths, final checks and cleanup reports. |
| `src/platform.rs` | macOS drive discovery, native Trash integration and Docker usage. |
| `src/tests.rs` | Filesystem fixtures, selection behavior and terminal rendering tests. |

A typical change crosses two places. For example, a new keyboard shortcut needs
an input handler in `main.rs` and a visible hint in `ui.rs`. Update the README
shortcut table in the same commit.

## Work on a change

Create a branch with a name that describes the outcome:

```bash
git switch -c improve-duplicate-results
```

Run the app from source with `cargo run --locked --release`. Use temporary
fixtures for cleanup work. Build examples with known contents so you can tell
whether the app selected, skipped or moved the intended item.

## Checks before committing

Run from the repository root on macOS:

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets
cargo test --locked --release
cargo build --locked --release
git diff --check
```

Use `cargo fmt --all` to apply formatting. Review Clippy warnings. The standard
test command skips tests marked `#[ignore]`.

To exercise native Trash recovery explicitly, run the disposable fixture test:

```bash
cargo test --locked --release native_round_trip -- --ignored
```

That test creates a file and folder, moves them to Trash, and restores them.
The separate `project_preflight` test is for read-only inspection of a supplied
inactive npm project and requires `MACCLEAN_TEST_PROJECT`.

## What to check in the terminal

- At 80 × 24, move between two projects with similarly named dependency folders.
  Check that you can identify each project and inspect its full path.
- Select a child and then its parent. Review should count the parent once.
- Open the Trash confirmation and cancel it. The selected items should stay in place.
- For a size change, check a sparse file. Its logical length and allocated size
  should appear under the correct labels.
- For a cleanup rule change, check both the warning and the key action offered
  beneath the result.

## Updating dependencies

Commit `Cargo.lock` with the application. To update one dependency, run
`cargo update -p PACKAGE`, replacing `PACKAGE` with the crate name. Review the
lockfile diff and run the checks above before committing.

## Preparing a release

1. Set the intended version in `Cargo.toml` and run `cargo build --release` to
   refresh `Cargo.lock` if needed.
2. Run the locked checks above and launch `./target/release/macclean`.
3. Update the README for user-visible changes. Summarize them in the release notes.
4. Commit the release and tag that commit with the matching `vX.Y.Z` version.
5. If distributing a binary, label its architecture and macOS build environment.
   Keep compiled artifacts out of the source commit.

## Reporting a bug

Include the macOS version, Mac architecture, terminal dimensions, scan mode,
screen name, keys pressed, expected result and actual result. Use sample paths
in screenshots or reports when real paths contain personal information.

