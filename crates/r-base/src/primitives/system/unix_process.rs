//! Trusted Unix process execution. Public entry points check the session
//! capability before evaluating arguments or opening any files.
use super::*;
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn flag(heap: &Heap, value: Option<ValueId>, default: bool, name: &str) -> Result<bool, EvalError> {
    let Some(value) = value else {
        return Ok(default);
    };
    match heap.object(value) {
        Some(RObject::Logical(values)) if values.len() == 1 && matches!(values[0], 0 | 1) => {
            Ok(values[0] == 1)
        }
        _ => Err(EvalError::Condition(format!(
            "'{name}' must be TRUE or FALSE"
        ))),
    }
}

#[derive(PartialEq)]
enum Destination {
    Console,
    Capture,
    Discard,
    File(String),
}

fn destination(
    heap: &Heap,
    interner: &SymbolInterner,
    value: Option<ValueId>,
    name: &str,
) -> Result<Destination, EvalError> {
    let Some(value) = value else {
        return Ok(Destination::Console);
    };
    if value == ValueId::NIL {
        return Ok(Destination::Discard);
    }
    if let Some(RObject::String(items)) = heap.object(value) {
        if items.len() != 1 {
            return Err(EvalError::Condition(format!(
                "'{name}' must be of length 1"
            )));
        }
        let path = interner.string_text(items[0]);
        return Ok(if path.is_empty() {
            Destination::Console
        } else {
            Destination::File(path.to_owned())
        });
    }
    Ok(if flag(heap, Some(value), false, name)? {
        Destination::Capture
    } else {
        Destination::Discard
    })
}

struct Request {
    command: String,
    capture: bool,
    wait: bool,
    input: Option<Vec<u8>>,
    timeout: u64,
}

pub(super) fn run(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    system2: bool,
) -> EvalResult {
    require_host_process(heap)?;
    let formals = if system2 {
        &[
            "command",
            "args",
            "stdout",
            "stderr",
            "stdin",
            "input",
            "env",
            "wait",
            "minimized",
            "invisible",
            "timeout",
            "receive.console.signals",
        ][..]
    } else {
        &[
            "command",
            "intern",
            "ignore.stdout",
            "ignore.stderr",
            "wait",
            "input",
            "show.output.on.console",
            "minimized",
            "invisible",
            "timeout",
            "receive.console.signals",
        ][..]
    };
    let bound = eval_matched_args(heap, interner, args, caller_env, formals)?;
    let mut command = bound[0]
        .and_then(|id| string_operand(heap, interner, id))
        .ok_or(EvalError::TypeError("invalid 'command' argument"))?;
    let wait = flag(heap, bound[if system2 { 7 } else { 4 }], true, "wait")?;
    let timeout =
        bound[if system2 { 10 } else { 9 }].map_or(0, |id| coercion::first_as_integer(heap, id));
    let timeout =
        u64::try_from(timeout).map_err(|_| EvalError::TypeError("invalid 'timeout' argument"))?;
    let input = if let Some(id) = bound[5].filter(|&id| id != ValueId::NIL) {
        let Some(RObject::String(lines)) = heap.object(id) else {
            return Err(
                EvalError::TypeError("'input' must be a character vector or 'NULL'").into(),
            );
        };
        let mut bytes = Vec::new();
        for &line in lines {
            bytes.extend_from_slice(interner.string_bytes(line));
            bytes.push(b'\n');
        }
        Some(bytes)
    } else {
        None
    };
    let capture = if system2 {
        // GNU system2 quotes the executable and redirection paths. The
        // caller supplies shell syntax for args (including shQuote) and env.
        let mut words = bound[6]
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        words.push(quote(&command));
        if let Some(id) = bound[1] {
            words.extend(string_vec(heap, interner, id));
        }
        command = words.join(" ");
        let mut out = destination(heap, interner, bound[2], "stdout")?;
        let err = destination(heap, interner, bound[3], "stderr")?;
        if err == Destination::Capture && out != Destination::Capture {
            conditions::signal_warning(heap, interner, "setting stdout = TRUE", caller_env)?;
            out = Destination::Capture;
        }
        match &out {
            Destination::File(path) => command.push_str(&format!(" > {}", quote(path))),
            Destination::Discard => command.push_str(" >/dev/null"),
            _ => {}
        }
        match &err {
            Destination::Capture => command.push_str(" 2>&1"),
            Destination::Discard => command.push_str(" 2>/dev/null"),
            Destination::File(_) if out == err => command.push_str(" 2>&1"),
            Destination::File(path) => command.push_str(&format!(" 2> {}", quote(path))),
            Destination::Console => {}
        }
        if input.is_none()
            && let Some(path) = bound[4]
                .and_then(|id| string_operand(heap, interner, id))
                .filter(|path| !path.is_empty())
        {
            command.push_str(&format!(" < {}", quote(&path)));
        }
        out == Destination::Capture
    } else {
        if flag(heap, bound[2], false, "ignore.stdout")? {
            command.push_str(" >/dev/null");
        }
        if flag(heap, bound[3], false, "ignore.stderr")? {
            command.push_str(" 2>/dev/null");
        }
        flag(heap, bound[1], false, "intern")?
    };
    execute(
        heap,
        interner,
        caller_env,
        Request {
            command,
            capture,
            wait,
            timeout,
            input,
        },
    )
}

fn execute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    request: Request,
) -> EvalResult {
    let Request {
        command,
        capture,
        wait,
        timeout,
        input,
    } = request;
    let background = !capture && !wait;
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(&command);
    if timeout != 0 {
        shell.process_group(0);
    }
    shell.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    if !background {
        shell.stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    let failed = |_: std::io::Error| EvalError::TypeError("error in running command");
    let mut child = shell.spawn().map_err(failed)?;
    if let Some(mut pipe) = child.stdin.take()
        && let Some(bytes) = input
    {
        // The child can write more than a pipeful before it reads stdin.
        // Drain both output channels concurrently with input delivery.
        std::thread::spawn(move || {
            let _ = pipe.write_all(&bytes);
        });
    }
    if background {
        std::thread::spawn(move || {
            let _ = wait_for_child(&mut child, timeout);
        });
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::Integer(vec![0])));
    }
    let (result, timed_out) = if timeout == 0 {
        (child.wait_with_output().map_err(failed)?, false)
    } else {
        wait_with_timeout(child, timeout).map_err(failed)?
    };
    let status = if timed_out {
        124
    } else {
        result
            .status
            .code()
            .or_else(|| result.status.signal())
            .unwrap_or(127)
    };
    if !capture {
        heap.io.emit_bytes(&result.stdout);
    }
    if !result.stderr.is_empty() {
        heap.io
            .emit_message(&String::from_utf8_lossy(&result.stderr));
    }
    if timed_out {
        let message = format!("command '{command}' timed out after {timeout}s");
        conditions::signal_warning(heap, interner, &message, caller_env)?;
    }
    if status == 127 {
        if capture {
            return Err(EvalError::TypeError("error in running command").into());
        }
        conditions::signal_warning(heap, interner, "error in running command", caller_env)?;
    }
    if !capture {
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::Integer(vec![status])));
    }
    if status != 0 && !timed_out {
        let message = format!("running command '{command}' had status {status}");
        conditions::signal_warning(heap, interner, &message, caller_env)?;
    }
    let lines = result
        .stdout
        .split_inclusive(|&b| b == b'\n')
        .map(|line| interner.intern_bytes(line.strip_suffix(b"\n").unwrap_or(line)))
        .collect();
    let output = heap.alloc(RObject::String(lines));
    heap.eval.visible = true;
    if status == 0 {
        return Ok(output);
    }
    let code = heap.alloc(RObject::Integer(vec![status]));
    copy_with_attrib(heap, interner, output, "status", code).map_err(RSignal::from)
}

// A timeout applies to the shell and its descendants. Keep the group leader
// unreaped until signalling it, so its pid cannot be reassigned meanwhile.
fn wait_for_child(
    child: &mut std::process::Child,
    timeout: u64,
) -> std::io::Result<(std::process::ExitStatus, bool)> {
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::time::{Duration, Instant};
    if timeout == 0 {
        return child.wait().map(|status| (status, false));
    }
    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status, false));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if kill_process_group(Pid::from_child(child), Signal::KILL).is_err() {
                child.kill()?;
            }
            return child.wait().map(|status| (status, true));
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn wait_with_timeout(
    mut child: std::process::Child,
    timeout: u64,
) -> std::io::Result<(std::process::Output, bool)> {
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("missing stdout pipe"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("missing stderr pipe"))?;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (status, timed_out) = std::thread::scope(|scope| {
        let output = scope.spawn(|| stdout.read_to_end(&mut out));
        let diagnostics = scope.spawn(|| stderr.read_to_end(&mut err));
        let result = wait_for_child(&mut child, timeout);
        for reader in [output, diagnostics] {
            reader
                .join()
                .map_err(|_| std::io::Error::other("process reader failed"))??;
        }
        result
    })?;
    Ok((
        std::process::Output {
            status,
            stdout: out,
            stderr: err,
        },
        timed_out,
    ))
}
