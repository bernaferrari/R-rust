//! Measurement probe for deep-evaluation stack behavior.
//!
//! Usage: depth_probe <stack_bytes> <scenario> <depth>
//!
//! Spawns one thread with exactly `stack_bytes` of stack, creates a fresh
//! session inside it, and evaluates the scenario at the requested depth.
//! Prints `ok:<detail>` or `err:<message>` on the probe's sole stdout line
//! so a driver can distinguish a clean R error from a host crash (which
//! terminates the process by signal with no line printed at all).

use r_runtime::embed::PureSession;

fn scenario_source(scenario: &str, depth: usize) -> String {
    match scenario {
        // Recursive closure descent — the methods-cacheMetaData shape.
        "closure" => format!(
            "h <- function(n) if (n == 0) 0 else h(n - 1); h({depth})"
        ),
        // Left-nested arithmetic: `1+1+...+1` with `depth` additions.
        "flatarith" => {
            let mut s = String::from("1");
            for _ in 0..depth {
                s.push_str("+1");
            }
            s
        }
        // Right-nested arithmetic: `1+(1+(1+...))`.
        "nestedarith" => {
            let mut s = String::from("1");
            for _ in 0..depth {
                s = format!("1+({s})");
            }
            s
        }
        // Nested brace blocks — pure evaluator recursion, no primitives.
        "braces" => {
            let mut s = String::new();
            for _ in 0..depth {
                s.push('{');
            }
            s.push('1');
            for _ in 0..depth {
                s.push('}');
            }
            s
        }
        // Recursive lapply pattern: each iteration applies a closure that
        // recurses through lapply again.
        "lapply" => format!(
            "f <- function(n) {{ if (n == 0) 0 else lapply(n - 1, f)[[1]] }}; f({depth})"
        ),
        // Deep promise forcing: chain of lazy arguments each forcing the next.
        "promise" => format!(
            "f <- function(x) x; g <- function(n) if (n == 0) 0 else f(g(n - 1)); g({depth})"
        ),
        // tryCatch-wrapped closure recursion — the catchability contract.
        "trycatch" => format!(
            "h <- function(n) if (n == 0) 0 else h(n - 1); tryCatch(h({depth}), error = function(e) paste(\"caught:\", conditionMessage(e)))"
        ),
        other => panic!("unknown scenario {other}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let stack_bytes: usize = args[1].parse().expect("stack bytes");
    let scenario = &args[2];
    let depth: usize = args[3].parse().expect("depth");
    let source = scenario_source(scenario, depth);
    let handle = std::thread::Builder::new()
        .stack_size(stack_bytes)
        .spawn(move || {
            let mut session = PureSession::new();
            if let Ok(budget) = std::env::var("RPORT_PROBE_BUDGET") {
                if let Ok(bytes) = budget.parse::<usize>() {
                    session.set_eval_stack_budget(Some(bytes));
                }
            }
            if let Ok(maxdepth) = std::env::var("RPORT_PROBE_MAXDEPTH") {
                if let Ok(depth) = maxdepth.parse::<u64>() {
                    let mut limits = r_runtime::host::RResourceLimits::default();
                    limits.max_eval_depth = depth;
                    limits.max_alloc_bytes = 0;
                    limits.max_arena_nodes = 0;
                    limits.max_execution_time_ms = 0;
                    session.set_resource_limits(limits);
                }
            }
            let result = session.eval_output(&source);
            let water = session.inner().heap.eval_stack_high_water;
            match result {
                Ok(output) => println!("ok:{}|water={water}", output.trim()),
                Err(message) => println!("err:{message}|water={water}"),
            }
        })
        .expect("spawn");
    let _ = handle.join();
}
