# Adversarial Safety Checks

`scripts/adversarial_safety_checks.sh` runs the deterministic adversarial gate
against the post-split crates. The script materializes a small consumer crate
under `target/adversarial-safety-harness` and tests `r-core` parsing plus the
`r-runtime::embed::PureSession` public embedding boundary. Errors are expected;
a Rust panic escaping any tested entry point is a failure.

Short/default mode:

```bash
scripts/adversarial_safety_checks.sh --check
```

Longer deterministic mode:

```bash
scripts/adversarial_safety_checks.sh --long
```

Custom iteration count:

```bash
scripts/adversarial_safety_checks.sh --iterations 10000
```

Coverage today:

- `r-core` parser inputs generated from R syntax punctuation, quotes, comments,
  malformed delimiters, and namespace-directive-shaped text must return
  `Ok`/`Err`, not panic.
- Selected `PureSession` evaluator and subset errors must stay contained as R
  errors.
- Generated token scripts crossing the embedding boundary must return normally;
  cooperative time limits bound inputs that express unbounded loops.
- Owned `RValue` conversion for generated numeric and string vectors must keep
  length and type shape.
- Generated handle lifecycles must not panic; removed handles must go stale and
  handles must not cross sessions.
- A resource-limited `while (TRUE)` evaluation must terminate with the
  runtime's time-limit error rather than escaping as a panic.

The generator is deterministic and uses `RPORT_ADVERSARIAL_ITERS` to scale work.
It requires no network, emulator, or corpus download.

## Retired monolith coverage

The pre-split harness also tested a hand-written Rust NAMESPACE directive
parser. That implementation did not survive the monolith split as a separately
testable Rust API, so directive extraction semantics are not claimed here. The
current harness includes malformed directive-shaped source in parser robustness
coverage only; re-adding directive-extraction coverage requires a real successor
implementation rather than a vacuous test target.
