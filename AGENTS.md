# Agent Instructions

Track issues in `.beads/issues.jsonl` and commit updates with the work.
Use `bd` locally for issue tracking. Git on `main` is the only sync mechanism.

## Build artifacts and checkpoints

Use `scripts/cargo_dev.sh` in place of `cargo` for local builds, checks and tests;
it preserves Cargo options, keeps the two newest executable variants per target
name, and clears cached compiler-warning logs larger than 10 MiB after seven days
while retaining libraries, object files, and incremental caches (preview manual
cleanup with `python3 scripts/prune_build_binaries.py` before adding `--apply`;
use `CARGO_TARGET_DIR` or `--target-dir` for an isolated cache).
Reuse each agent's existing target directory. After an agent finishes, clean its
temporary target directory once its validation evidence has been recorded.
Leave the user's compilation settings unchanged unless explicitly requested.

Commit and push small verified milestones throughout long tasks. Concurrent
agents edit only assigned files; repository-wide restores and formatting can
erase another agent's unfinished work.

## Merge discipline (v0.1 freeze forward)

Before merging any branch or worktree state to `main`, ALL of these must pass
on the exact tree being merged — not on a parent or a neighbor:

1. `scripts/cargo_dev.sh clippy --workspace --all-targets` — zero warnings
   (never add `#[allow]` suppressions; fix the lint properly, except minimal
   documented carve-outs for bit-exact Fortran/C numerical ports, FFI/exported
   signatures, or provenance-preserving ported names)
2. `cargo fmt --all --check` — clean
3. `scripts/cargo_dev.sh test -p r-core -p r-base` — green
4. For behavior-touching changes: the relevant conformance cases or
   oracle probes byte-verified

The December regression burst (1285 → 1266 conformance in 82 commits) happened
because gates ran on pre-merge states. Measure the merge, not the pieces.

## Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work atomically
bd close <id>         # Complete work
bd export -o .beads/issues.jsonl  # Review the diff before committing
```

## Non-Interactive Shell Commands

**ALWAYS use non-interactive flags** with file operations to avoid hanging on confirmation prompts.

Shell commands like `cp`, `mv`, and `rm` may be aliased to include `-i` (interactive) mode on some systems, causing the agent to hang indefinitely waiting for y/n input.

**Use these forms instead:**
```bash
# Force overwrite without prompting
cp -f source dest           # NOT: cp source dest
mv -f source dest           # NOT: mv source dest
rm -f file                  # NOT: rm file

# For recursive operations
rm -rf directory            # NOT: rm -r directory
cp -rf source dest          # NOT: cp -r source dest
```

**Other commands that may prompt:**
- `scp` - use `-o BatchMode=yes` for non-interactive
- `ssh` - use `-o BatchMode=yes` to fail instead of prompting
- `apt-get` - use `-y` flag
- `brew` - use `HOMEBREW_NO_AUTO_UPDATE=1` env var

## Session completion

1. File follow-up issues and close completed work.
2. Export issues with `bd export -o .beads/issues.jsonl`. Review the diff for
   unrelated changes or missing records and commit the relevant updates.
3. Integrate the latest remote changes and run the gates above on the exact
   tree to publish. Repeat the checks if the tree changes.
4. Push the verified commit to `main` and verify the remote commit and local
   status. Resolve push failures before handing off.

Keep tracker databases local. Do not configure a separate tracker remote or
push tracker branches.
