//! Host process execution, session timing, sleep, core count, and quit primitives.

use super::super::*;
#[cfg(all(unix, not(target_os = "android")))]
use super::unix_process;

pub(in crate::primitives) fn require_host_process(heap: &Heap) -> Result<(), EvalError> {
    if heap.io.host_process_allowed() {
        Ok(())
    } else {
        Err(EvalError::TypeError(
            "host process access is disabled for this session",
        ))
    }
}

/// Build an R-requested child process with the session's environment.
/// Apply values directly to the child, so shell metacharacters in a value
/// stay literal. A call-specific system2(env=...) assignment still wins.
pub(in crate::primitives) fn child_command(
    heap: &Heap,
    program: &str,
) -> Result<std::process::Command, EvalError> {
    require_host_process(heap)?;
    let mut command = std::process::Command::new(program);
    if let Some(temp) = heap.io.environment_value("R_SESSION_TMPDIR") {
        command.env("R_SESSION_TMPDIR", temp);
    }
    for (name, value) in &heap.io.env_vars {
        if name.is_empty() || name.contains(['=', '\0']) {
            continue;
        }
        if let Some(value) = value {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
    }
    Ok(command)
}

pub(in crate::primitives) fn process_id() -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        1
    } // A browser worker has one isolated process namespace.
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::process::id()
    }
}

/// GNU's `R_getProcTime` snapshot: process CPU usage from the host and
/// elapsed wall time since this session's creation. Non-Unix hosted
/// targets that lack a safe getrusage adapter retain zero CPU slots, but
/// the elapsed slot is portable across native and wasm sessions.
fn proc_time_values(heap: &Heap) -> [f64; 5] {
    let cpu = r_system_math::process_cpu_time().unwrap_or_default();
    [
        cpu.user_seconds,
        cpu.system_seconds,
        heap.timing.elapsed_seconds(),
        cpu.child_user_seconds,
        cpu.child_system_seconds,
    ]
}

/// Allocate the five-slot named/classed proc_time vector matching
/// GNU's do_proctime.
fn proc_time_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: [f64; 5],
) -> EvalResult {
    let values = heap.alloc(RObject::Real(values.to_vec()));
    let names = heap.alloc(RObject::String(
        [
            "user.self",
            "sys.self",
            "elapsed",
            "user.child",
            "sys.child",
        ]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect(),
    ));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("proc_time")]));
    let with_names =
        copy_with_attrib(heap, interner, values, "names", names).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_names, "class", class).map_err(RSignal::from)
}

/// system.time(expr) — times the raw expression exactly as GNU,
/// returning the proc.time-shaped named vector.
pub fn system_time_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw_expr = match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => *car,
        _ => ValueId::NIL,
    };
    let start = proc_time_values(heap);
    let _ = eval(heap, interner, raw_expr, caller_env)?;
    let end = proc_time_values(heap);
    let delta = [
        end[0] - start[0],
        end[1] - start[1],
        end[2] - start[2],
        end[3] - start[3],
        end[4] - start[4],
    ];
    let result = proc_time_object(heap, interner, delta)?;
    heap.eval.visible = true;
    Ok(result)
}

pub(in crate::primitives) fn proc_time_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    proc_time_object(heap, interner, proc_time_values(heap))
}

/// system2 — command execution: stdout=TRUE captures output lines as a
/// character vector; the bare form returns the exit status invisibly.
#[cfg(all(unix, not(target_os = "android")))]
pub fn system2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    unix_process::run(heap, interner, args, caller_env, true)
}

#[cfg(not(all(unix, not(target_os = "android"))))]
pub fn system2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    require_host_process(heap)?;
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "command", "args", "stdout", "stderr", "stdin", "input", "env", "wait",
        ],
    )?;
    let command = bound[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_default();
    let cmd_args: Vec<String> = match bound[1] {
        Some(v) => {
            let interned = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            interned
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let capture = bound[2]
        .and_then(|v| {
            if matches!(heap.object(v), Some(RObject::Logical(_))) {
                logical_or_na(heap, v)
            } else {
                // stdout = "path" redirects; treated as no capture here.
                Some(false)
            }
        })
        .unwrap_or(false);
    let output = child_command(heap, &command)?.args(&cmd_args).output();
    match output {
        Ok(result) => {
            if capture {
                let text = String::from_utf8_lossy(&result.stdout);
                let lines: Vec<_> = text
                    .split('\n')
                    .filter(|l| !l.is_empty())
                    .map(|l| interner.intern_string(l))
                    .collect();
                return Ok(heap.alloc(RObject::String(lines)));
            }
            let status = result.status.code().unwrap_or(0);
            Ok(heap.alloc(RObject::Integer(vec![status])))
        }
        Err(e) => Err(RSignal::from(EvalError::Condition(format!(
            "system2 failed: {e}"
        )))),
    }
}

/// Host identity and locale probes query the host itself. In particular,
/// a session PATH must never redirect the runtime's own tools.
pub(super) fn run_command_output(
    heap: &Heap,
    cmd: &str,
    args: &[&str],
) -> Result<String, std::io::Error> {
    if !heap.io.host_process_allowed() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let output = std::process::Command::new(cmd).args(args).output()?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(all(unix, not(target_os = "android")))]
pub(in crate::primitives) fn system_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    unix_process::run(heap, interner, args, caller_env, false)
}

#[cfg(not(all(unix, not(target_os = "android"))))]
pub(in crate::primitives) fn system_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    require_host_process(heap)?;
    // system(cmd, intern): intern=FALSE streams child output and
    // returns the exit status invisibly; intern=TRUE captures
    // stdout into a character vector — one element per line —
    // exactly as GNU.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut intern = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("intern") => {
                intern = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1);
            }
            _ => positional.push(v),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let command = positional
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let (stdout, status) = child_command(heap, "sh")?
        .arg("-c")
        .arg(&command)
        .output()
        .map(|out| (out.stdout, out.status.code().unwrap_or(0)))
        .unwrap_or((Vec::new(), 127));
    if intern {
        // GNU splits captured output into lines; a trailing newline
        // does not yield a spurious empty final element.
        let stdout = String::from_utf8_lossy(&stdout);
        let mut lines: Vec<r_core::intern::InternedStr> = stdout
            .split('\n')
            .map(|line| interner.intern_string(line))
            .collect();
        if matches!(lines.last(), Some(last) if interner.string_text(*last).is_empty()) {
            lines.pop();
        }
        heap.eval.visible = true;
        return Ok(heap.alloc(RObject::String(lines)));
    }
    // Child stdout is part of the console's chronological byte stream:
    // routing through IoState preserves the transcript across the
    // split output lanes, rather than writing only the
    // legacy buffer.
    heap.io.emit_bytes(&stdout);
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Integer(vec![status])))
}

pub(in crate::primitives) fn quit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let Some(RObject::String(save_vec)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    };
    let Some(&save_id) = save_vec.first() else {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    };
    let save = interner.string_text(save_id);
    if save == "\0NA" {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    }
    if !matches!(save, "default" | "no" | "yes" | "ask" | "noask") {
        return Err(EvalError::Condition("unrecognized value of 'save'".to_string()).into());
    }
    let status = first_as_integer(heap, operands[1]);
    if status == r_core::object::NA_INTEGER {
        return Err(EvalError::TypeError("invalid 'status' argument").into());
    }
    let run_last = match coerce_logical_scalar(heap, operands[2])? {
        Some(flag) => flag,
        None => return Err(EvalError::TypeError("invalid 'runLast' argument").into()),
    };
    if run_last {
        let global_env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
        let base_env = heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV);
        for (hook_name, env) in [(".Last", global_env), (".Last.sys", base_env)] {
            let sym = interner.intern_symbol(hook_name);
            let found = r_core::env::lookup(heap, env, sym)
                .filter(|(_, binding)| !binding.active)
                .map(|(_, binding)| binding.value);
            if let Some(val) = found
                && matches!(
                    heap.object(val),
                    Some(RObject::Closure { .. } | RObject::Primitive { .. })
                )
            {
                let sym_obj = heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                });
                let call = heap.alloc(RObject::Language {
                    car: sym_obj,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let roots = heap.eval.eval_roots.frame();
                roots.protect(call);
                let _ = eval(heap, interner, call, env)?;
            }
        }
    }
    Err(RSignal::Quit(status))
}

pub(in crate::primitives) fn sys_sleep_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let secs = match heap.object(ops[0]) {
        Some(RObject::Real(v)) if v.len() == 1 && v[0].is_finite() && v[0] >= 0.0 => v[0],
        Some(RObject::Integer(v))
            if v.len() == 1 && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            f64::from(v[0])
        }
        _ => return Err(EvalError::Condition("invalid 'time' value".to_string()).into()),
    };
    #[cfg(not(target_arch = "wasm32"))]
    if secs > 0.0 {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    }
    #[cfg(target_arch = "wasm32")]
    let _ = secs;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn detect_cores_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    #[cfg(target_arch = "wasm32")]
    let cores = 1i32;
    #[cfg(not(target_arch = "wasm32"))]
    let cores = std::thread::available_parallelism()
        .map(|n| n.get().min(i32::MAX as usize) as i32)
        .unwrap_or(1);
    Ok(heap.alloc(RObject::Integer(vec![cores])))
}
