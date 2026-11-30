# Adversarial Safety Checks

The pre-split adversarial parser/evaluator harness is currently retired. Its
implementation lived in the deleted monolithic `rmath` crate, and the checked-in
`scripts/adversarial_safety_checks.sh` wrapper still invokes that removed package.
Running the wrapper today therefore does not validate the current workspace.

No migrated adversarial corpus exists in `r-core`, `r-base`, or `r-runtime` yet.
Do not treat the old documentation or the presence of the shell wrapper as
coverage evidence. Reintroducing the harness requires porting the deterministic
cases to the post-split crates and repairing the script in the same change.

The historical coverage shape was:

- parser inputs generated from R syntax punctuation, quotes, comments, and
  malformed delimiters had to return `Ok`/`Err`, not panic
- NAMESPACE directive parsing covered comments, strings, nested calls, malformed
  calls, `export`, `exportPattern`, `import`, `importFrom`, `S3method`, and
  `useDynLib`
- selected evaluator and subset errors had to stay contained as R errors
- owned `RValue` conversion for generated numeric and string vectors had to keep
  length and type shape

That list is retained only as the acceptance shape for a future migration, not
as a claim about current executable coverage.
