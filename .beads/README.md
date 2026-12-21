# Project issues

Git tracks the issue records in `issues.jsonl` on `main`. Keep local database
files and connection settings out of Git. There is no separate sync branch.

Use `bd ready` to list available work and `bd show <id>` to inspect an issue.
After updating issues, run `bd export -o .beads/issues.jsonl` and review the
diff before committing. Preserve records added by other contributors.
