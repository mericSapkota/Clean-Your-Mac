# macclean

A keyboard-driven macOS storage explorer and cleaner written in Rust. The included executable is for Apple silicon. Launch it in Terminal at 80 × 24 or larger.

**[Download the latest release →](https://github.com/mericSapkota/Clean-Your-Mac/releases/latest)**

No installation, elevated privileges or automatic scan. Run as your own user. Press **s** to begin. Scans only collect information. If your startup disk is almost full, begin with Smart Scan. A large index can use hundreds of MiB of memory, and Deep Scan reads substantially more data.

## Workflow

1. Press **v** to review drives. The internal startup filesystem is always included. Press Space on an optional mounted local volume to include it in the next scan. Restart to refresh the drive list if you attach another drive.
2. Press **s** for Smart Scan or **d** for Deep Scan. Esc cancels. Inspect **Skipped paths** for coverage gaps. The total is marked incomplete when reads fail. The list keeps the first 2,000 issues.
3. Use arrows or **j/k** to highlight a category, then Enter to focus. Esc returns to navigation. Use **i** for the full path and reason. In Disk explorer, Enter opens a directory and Backspace goes up. **/** filters the current list by path, Enter applies, Esc clears. **o** reverses sort order. On Developer, **b** optionally queries Docker Desktop's local socket for reported usage. It never prunes Docker data.
4. Press Space to select or deselect any scanned file or folder. The status line shows the cleanup warning. The same item shares its selection across views. Parent and child selections cannot overlap.
5. Press **r** for Review. Inspect the paths before proceeding. **x** clears all selections. Clear any filter before confirming. Press **c** to open confirmation. Only **Shift+Y** authorizes the move. Any other key cancels the prompt.
6. Read the moved and skipped results. Use Finder's Trash to restore items before emptying it. macclean never empties Trash. Moving files to Trash does not itself reclaim the reported bytes.
7. Press **?** for help, **h** for the dashboard or **q** to quit outside a dialog. The scan and selections are held in memory. A completed new scan replaces the previous results.

## Coverage and safeguards

- The scanner walks the accessible startup tree, including hidden files. It skips virtual device and network roots, the separate system volume mount tree, and unselected volumes. It does not follow symbolic links. It reports unreadable folders and offline placeholders. macOS privacy controls can limit access. Inspect skipped paths before deciding whether you want to grant your terminal more access.
- Disk explorer, Review and the selected total show allocated disk space. The dashboard scan summary shows logical size. Hard links count once. APFS clones, sparse files, compression and snapshots can make actual free space differ. Large files uses allocated disk space for its column, sort order and 100 MiB cutoff. The highlighted item shows its reason, disk usage and available action. For protected folders, inspect the blocking path with i.
- Manual selections can include sensitive paths, dependencies and incomplete folders. Selecting a folder includes all its contents, including entries the scan could not read. macOS permissions apply. Path rules cannot recognize every private file or backup. Check the selection yourself.
- Preselection is limited to known package caches and log or temporary files in specific Library locations with at least 30 days since modification. Modification dates do not prove disuse. Other caches, large files, dependencies, duplicate files and possible leftovers require manual selection.
- Developer checks cover node_modules, Cargo target folders, Python .venv and bytecode caches, Xcode DerivedData, and common package caches. For project dependencies, the latest relevant modification must be at least 90 days old. Signals include source files, manifests, locks, installed dependencies and Git HEAD reflog modification when available. Activity detection checks process working directories with lsof. A running process may use files outside its working directory. Close projects and apps before cleaning. Missing activity evidence and detected shared workspaces produce a warning. Keep your manifests and lockfiles.
- App leftovers are guesses based on bundle IDs and local app names. The Application Support folder can contain important saved work. Check it carefully.
- Deep Scan compares eligible nonempty local files by size, BLAKE3 and byte comparison. Protected files and managed dependency contents are excluded. Selecting the last verified copy shows a warning, including when a selected folder contains that copy.
- Before using Foundation's native Trash operation, macclean rechecks paths, metadata, scanned directory contents. Filesystems can change during these checks. Avoid concurrent edits. A failed operation is reported without a permanent deletion fallback.

## Build and test

Use a recent stable Rust toolchain and Xcode Command Line Tools on macOS. Allow space for Cargo dependencies and build artifacts.

```sh
cargo build --locked --release
./target/release/macclean
cargo test --locked --release
```

An optional integration test moves a newly created disposable file and directory to native Trash and restores them using the returned destinations.

```sh
cargo test --locked --release native_round_trip -- --ignored
```

To install from source on your Cargo path, run `cargo install --locked --path .`. To undo that installation, run `cargo uninstall macclean`. For the standalone copy, simply move the executable to Trash when finished.
